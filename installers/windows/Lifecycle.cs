// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

using System;
using System.Diagnostics;
using System.IO;
using System.Security.AccessControl;
using System.Security.Principal;
using System.ServiceProcess;
using System.Text.RegularExpressions;
using Microsoft.Win32;

internal static partial class Setup {
    static readonly SecurityIdentifier SystemSid = new SecurityIdentifier("S-1-5-18");
    static readonly SecurityIdentifier Admins = new SecurityIdentifier("S-1-5-32-544");
    static string Exe, Admin, Config, Data, Command;
    static SecurityIdentifier Owner;
    static int Port;

    static void CheckOwner(string path) {
        var info = new DirectoryInfo(path);
        Check((info.Attributes & FileAttributes.ReparsePoint) == 0, "Refusing a redirected directory");
        var acl = info.GetAccessControl();
        var id = acl.GetOwner(typeof(SecurityIdentifier));
        Check(id.Equals(SystemSid) || id.Equals(Admins), "Directory must belong to SYSTEM or Administrators");
        foreach (FileSystemAccessRule rule in acl.GetAccessRules(true, true, typeof(SecurityIdentifier))) {
            if (rule.AccessControlType != AccessControlType.Allow || rule.IdentityReference.Equals(SystemSid)
                || rule.IdentityReference.Equals(Admins)
                || rule.IdentityReference.Value == "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464") continue;
            const FileSystemRights write = FileSystemRights.Write | FileSystemRights.ChangePermissions |
                FileSystemRights.Delete | FileSystemRights.DeleteSubdirectoriesAndFiles | FileSystemRights.TakeOwnership;
            Check((rule.FileSystemRights & write) == 0, "Directory allows non-administrator writes");
        }
    }
    static void Folder(string path, SecurityIdentifier reader, FileSystemRights rights) {
        Check(!Directory.Exists(path) && !File.Exists(path), "Refusing existing installation contents");
        var acl = new DirectorySecurity();
        acl.SetAccessRuleProtection(true, false);
        acl.SetOwner(SystemSid);
        foreach (var id in new [] { SystemSid, Admins, reader }) {
            if (id == null) continue;
            acl.AddAccessRule(new FileSystemAccessRule(id, id == reader ? rights : FileSystemRights.FullControl,
                InheritanceFlags.ContainerInherit | InheritanceFlags.ObjectInherit, PropagationFlags.None, AccessControlType.Allow));
        }
        var dir = Directory.CreateDirectory(path, acl);
        Check(dir.GetAccessControl().GetOwner(typeof(SecurityIdentifier)).Equals(SystemSid) &&
            (dir.Attributes & FileAttributes.ReparsePoint) == 0, "Unsafe directory owner");
    }
    static void Local(string path) {
        var drive = new DriveInfo(Path.GetPathRoot(path));
        Check(drive.DriveType == DriveType.Fixed && drive.DriveFormat == "NTFS", "Choose a local NTFS volume");
        Check(drive.AvailableFreeSpace >= (9L << 30), "Allow at least 9 GiB free before installation");
    }
    static void Sc(string args) {
        Run(Path.Combine(Environment.SystemDirectory, "sc.exe"), args);
    }
    static bool ManagedService() {
        using (var service = Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Services\" + Name)) {
            if (service == null) return false;
            Check(Command.Equals(service.GetValue("ImagePath")) && Account.Equals(service.GetValue("ObjectName")),
                "Different service registration. Back up the existing installation and follow the upgrade guide");
            return true;
        }
    }
    static void Stop() {
        using (var sc = new ServiceController(Name)) {
            if (sc.Status != ServiceControllerStatus.Stopped) {
                if (sc.Status != ServiceControllerStatus.StopPending) sc.Stop();
                sc.WaitForStatus(ServiceControllerStatus.Stopped, TimeSpan.FromSeconds(90));
            }
        }
    }
    static void Start() {
        using (var sc = new ServiceController(Name)) {
            if (sc.Status == ServiceControllerStatus.Stopped) sc.Start();
            sc.WaitForStatus(ServiceControllerStatus.Running, TimeSpan.FromSeconds(120));
        }
    }
    static void Register() {
        Sc("create " + Name + " binPath= \"" + Command.Replace("\"", "\\\"") +
            "\" start= disabled obj= \"" + Account + "\"");
        Sc("sidtype " + Name + " unrestricted");
        Sc("failure " + Name + " reset= 86400 actions= restart/5000/restart/30000/restart/300000");
        Sc("config " + Name + " start= auto");
    }
    static void CheckDeployment(string dir) {
        CheckOwner(dir);
        foreach (var file in new [] { Exe, Admin }) {
            Check((File.GetAttributes(file) & FileAttributes.ReparsePoint) == 0, "Refusing redirected executable");
            Check(Hex(File.ReadAllBytes(file)) == (file == Exe ? Payload.Server : Payload.Admin),
                "Installed binary failed integrity check");
        }
    }
    static void Bootstrap(RegistryKey key) {
        var sid = (SecurityIdentifier)new NTAccount(@"NT SERVICE\" + Name).Translate(typeof(SecurityIdentifier));
        Folder(Root, null, 0);
        Folder(Path.Combine(Root, "config"), sid, FileSystemRights.ReadAndExecute);
        Folder(Path.Combine(Root, "access"), Owner, FileSystemRights.ReadAndExecute);
        // Allow creation of the retention draft without granting write access to existing keys.
        var access = new DirectoryInfo(Path.Combine(Root, "access"));
        var grant = access.GetAccessControl();
        grant.AddAccessRule(new FileSystemAccessRule(Owner, FileSystemRights.CreateFiles, AccessControlType.Allow));
        access.SetAccessControl(grant);
        Folder(Path.Combine(Root, "backups"), sid, FileSystemRights.Modify);
        Folder(Path.Combine(Root, "logs"), sid, FileSystemRights.Modify);
        Folder(Path.Combine(Root, "integration"), null, 0);
        // init requires an absent leaf. Only SYSTEM and administrators can replace the parent.
        var parent = Path.GetDirectoryName(Data);
        if (parent != Root) Folder(parent, null, 0);
        Initialize(Root, Data, Exe, Port);
        Run(Path.Combine(Environment.SystemDirectory, "icacls.exe"),
            Quote(Data) + " /grant:r *" + sid.Value + ":(OI)(CI)M /T");
        key.SetValue("Data", Data);
        key.SetValue("User", Owner.Value);
        key.SetValue("Port", Port);
        key.Flush();
    }
    static void SelectExecutables(string dir) {
        var programs = Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles);
        Check(Path.GetDirectoryName(dir) == programs && Regex.IsMatch(Path.GetFileName(dir),
            @"\A[A-Za-z0-9][A-Za-z0-9 _-]{0,62}[A-Za-z0-9]\z"), "Choose a direct subfolder of Program Files");
        Exe = Path.Combine(dir, "rustyhistorian.exe");
        Admin = Path.Combine(dir, "rustyhistorian-admin.exe");
    }
    // Interactive only. Accept no caller-supplied executable, arguments or profile path.
    // Failure codes identify the stage without logging a SID, command line or credentials.
    static int LaunchAdmin() {
        int stage = 11;
        try {
            string dir;
            using (var user = WindowsIdentity.GetCurrent())
            using (var setup = Registry.LocalMachine.OpenSubKey(Key))
            using (var installed = Registry.LocalMachine.OpenSubKey(@"SOFTWARE\RustyHistorian\Installer")) {
                if (!Environment.UserInteractive || user.IsSystem || setup == null || installed == null ||
                    !user.User.Value.Equals(setup.GetValue("User"))) return stage;
                stage = 12;
                dir = ((string)installed.GetValue("InstallLocation")).TrimEnd('\\');
            }
            SelectExecutables(dir);
            stage = 13;
            CheckDeployment(dir);
            var profile = Path.Combine(Root, "access", "admin.json");
            if (!File.Exists(profile)) return stage;
            stage = 14;
            using (var app = Process.Start(new ProcessStartInfo {
                FileName = Admin, WorkingDirectory = dir, UseShellExecute = false,
                Arguments = "--profile " + Quote(profile)
            })) {
                stage = 15;
                if (!app.WaitForInputIdle(15000) || app.HasExited) return stage;
            }
            return 0;
        } catch (Exception) {
            return stage;
        }
    }
    static void Execute(string[] args) {
        Check(WindowsIdentity.GetCurrent().IsSystem && args.Length == 6, "Run from Windows Installer");
        var action = args[0];
        // Strip a sentinel appended after the MSI directory's final backslash.
        Check(args[1].EndsWith("|"), "Invalid installation folder");
        var dir = args[1].Substring(0, args[1].Length-1).TrimEnd('\\');
        SelectExecutables(dir);
        Config = Path.Combine(Root, "config", "server.json");
        using (var key = Registry.LocalMachine.CreateSubKey(Key)) {
            var existing = key.GetValue("Data") as string;
            Data = existing ?? args[2];
            if (Data != Path.Combine(Root, "data"))
                Check(Regex.IsMatch(Data, @"\A[A-Za-z]:\\[A-Za-z0-9][A-Za-z0-9 _-]{0,61}[A-Za-z0-9]\\data\z"),
                    "Choose a fresh local path like D:\\RustyHistorian\\data");
            Command = Quote(Exe) + " windows-service " + Quote(Data) + " " + Quote(Config);
            if (action == "rollback") {
                string pending = key.GetValue("Pending") as string;
                if (pending == null) return;
                if (pending == "new" && ManagedService()) { Stop(); Sc("delete " + Name); }
                if (pending == "existing") { if (!ManagedService()) Register(); Start(); }
                key.DeleteValue("Pending", false);
                return;
            }
            if (action == "commit") { key.DeleteValue("Pending", false); return; }
            if (action == "prepare" || action == "remove") {
                Check(key.GetValue("Pending") == null, "Incomplete setup. Inspect setup status and recover first");
                bool registered = ManagedService();
                Check(!registered || existing != null, "Preserve the previous service and follow the upgrade guide");
                if (action != "remove") {
                    Step = "Check folders, local user, port and disk reserve";
                    Local(dir); Local(Root); Local(Data);
                    Check(File.Exists(Path.Combine(Environment.SystemDirectory,"vcruntime140.dll")),
                        "Install the Microsoft Visual C++ x64 runtime");
                    if (Directory.Exists(dir)) {
                        CheckOwner(dir);
                        Check(existing != null || args[5] == "{F3B232D0-CCAF-4EF5-BE66-81AEF50C9B42}" ||
                            Directory.GetFileSystemEntries(dir).Length == 0, "Installation directory must be empty");
                    }
                    if (existing == null) {
                        Check(!Directory.Exists(Root) && !Directory.Exists(Path.GetDirectoryName(Data)),
                            "Existing unmanaged state. Follow the upgrade guide");
                        Check(Regex.IsMatch(args[3], @"\AS-1-(5-21|12-1)(-\d+){4}\z"), "Use a named local or domain user");
                        Owner = new SecurityIdentifier(args[3]);
                        Owner.Translate(typeof(NTAccount));
                        Check(int.TryParse(args[4], out Port) && Port >= 1024 && Port <= 65535, "Invalid TCP port");
                    } else {
                        CheckOwner(Root);
                        Check(Directory.Exists(Data) && File.Exists(Config), "Missing registered data or configuration");
                    }
                }
                key.SetValue("Pending", registered ? "existing" : "new");
                key.Flush();
                if (registered) {
                    Step = "Stop the registered historian service";
                    Stop();
                    if (action == "remove") Sc("delete " + Name);
                }
                return;
            }
            Check(action == "configure" && key.GetValue("Pending") != null, "Setup transaction missing");
            Step = "Verify binaries and register service";
            CheckDeployment(dir);
            if (!ManagedService()) Register();
            if (existing == null) {
                Owner = new SecurityIdentifier(args[3]);
                Port = int.Parse(args[4]);
                Bootstrap(key);
            }
            Step = "Check the configuration and recover the existing store";
            Run(Exe, "check-config " + Quote(Config));
            Start();
            Step = "Verify mutual TLS and native WAL readiness";
            Run(Admin, "--probe " + Quote(Path.Combine(Root, "access", "admin.json")));
        }
    }
    public static int Main(string[] args) {
        if (args.Length == 1 && args[0] == "launch") return LaunchAdmin();
        try {
            Execute(args);
            return 0;
        } catch (Exception ex) {
            // Fixed registry location, no operational file opened on an unsafe path.
            if (WindowsIdentity.GetCurrent().IsSystem) {
                using (var key = Registry.LocalMachine.CreateSubKey(Key)) {
                    key.SetValue("LastFailure", Step + " - " + ex.GetType().Name +
                        (ex is InvalidOperationException ? " - " + ex.Message : ""));
                }
            }
            return 1;
        }
    }
}
