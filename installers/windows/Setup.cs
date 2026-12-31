// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Security.AccessControl;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Security.Principal;
using System.ServiceProcess;
using System.Text;
using System.Text.RegularExpressions;
using System.Web.Script.Serialization;
using Microsoft.Win32;

// Compiled for the inbox .NET Framework. Only the MSI's embedded copy runs elevated.
internal static partial class Setup {
    const string Name = "RustyHistorian";
    const string Account = @"NT AUTHORITY\LocalService";
    const string Key = @"SOFTWARE\RustyHistorian\Setup";
    static readonly string Root = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.CommonApplicationData), Name);
    static readonly JavaScriptSerializer Json = new JavaScriptSerializer();
    static string Step = "Check Windows installation prerequisites";
    static string Quote(string value) {
        if (value.Contains("\"") || value.EndsWith("\\")) throw new ArgumentException();
        return "\"" + value + "\"";
    }
    static void Check(bool ok, string detail) {
        if (!ok) throw new InvalidOperationException(detail);
    }
    static string Hex(byte[] value) {
        using (var h = SHA256.Create()) return BitConverter.ToString(h.ComputeHash(value)).Replace("-", "").ToLowerInvariant();
    }
    static void Write(string file, string text) {
        using (var stream = new FileStream(file, FileMode.CreateNew, FileAccess.Write, FileShare.None)) {
            var bytes = Encoding.UTF8.GetBytes(text);
            stream.Write(bytes, 0, bytes.Length);
            stream.Flush(true);
        }
    }
    static string Run(string file, string args, string input = null) {
        var start = new ProcessStartInfo(file, args) {
            WorkingDirectory = Path.GetDirectoryName(file), UseShellExecute = false, CreateNoWindow = true,
            RedirectStandardInput = true, RedirectStandardOutput = true, RedirectStandardError = true
        };
        using (var child = Process.Start(start)) {
            var output = child.StandardOutput.ReadToEndAsync();
            var error = child.StandardError.ReadToEndAsync();
            if (input != null) child.StandardInput.WriteLine(input);
            child.StandardInput.Close();
            if (!child.WaitForExit(90000)) {
                child.Kill();
                throw new System.TimeoutException(Step);
            }
            Check(child.ExitCode == 0, Path.GetFileName(file) + " failed (" + child.ExitCode + ")");
            error.Wait();
            return output.Result;
        }
    }

    static CngKey NewKey() {
        var options = new CngKeyCreationParameters {
            ExportPolicy = CngExportPolicies.AllowPlaintextExport,
            Provider = CngProvider.MicrosoftSoftwareKeyStorageProvider
        };
        options.Parameters.Add(new CngProperty("Length", BitConverter.GetBytes(2048), CngPropertyOptions.None));
        return CngKey.Create(CngAlgorithm.Rsa, null, options);
    }
    static string Pem(string kind, byte[] bytes) {
        return "-----BEGIN " + kind + "-----\n" + Convert.ToBase64String(bytes, Base64FormattingOptions.InsertLineBreaks)
            + "\n-----END " + kind + "-----\n";
    }
    static byte[] Issue(string role, RSA subject, RSA ca, X500DistinguishedName issuer, bool root) {
        bool server = role == "server";
        var request = new CertificateRequest(root ? issuer : new X500DistinguishedName("CN=RustyHistorian " + role),
            subject, HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
        request.CertificateExtensions.Add(new X509BasicConstraintsExtension(root, root, 0, true));
        request.CertificateExtensions.Add(new X509KeyUsageExtension(root ? X509KeyUsageFlags.KeyCertSign :
            X509KeyUsageFlags.DigitalSignature, true));
        request.CertificateExtensions.Add(new X509SubjectKeyIdentifierExtension(request.PublicKey, false));
        if (!root) request.CertificateExtensions.Add(new X509EnhancedKeyUsageExtension(
            new OidCollection { new Oid(server ? "1.3.6.1.5.5.7.3.1" : "1.3.6.1.5.5.7.3.2") }, false));
        if (server) request.CertificateExtensions.Add(new X509Extension("2.5.29.17",
            new byte[] { 48, 6, 135, 4, 127, 0, 0, 1 }, false));
        var serial = new byte[16];
        using (var random = RandomNumberGenerator.Create()) random.GetBytes(serial);
        var now = DateTimeOffset.UtcNow;
        using (var cert = request.Create(issuer, X509SignatureGenerator.CreateForRSA(ca, RSASignaturePadding.Pkcs1),
            now.AddMinutes(-10), now.AddDays(root ? 730 : 365), serial)) return cert.RawData;
    }

    // Only on a new, ACL-protected tree. The signing key is ephemeral, never installed.
    internal static void Initialize(string home, string data, string exe, int port) {
        Step = "Initialize the new native store and source";
        Run(exe, "init " + Quote(data));
        string result = Run(exe, "run " + Quote(data), "{\"op\":\"register_source\",\"source\":1,\"epoch\":1}");
        Check(result.Contains("\"status\":\"ok\""), "Source registration failed");
        Step = "Generate local identities";
        var permissions = new List<object>();
        var additional = new List<object>();
        using (var rootKey = NewKey())
        using (var ca = new RSACng(rootKey)) {
            var issuer = new X500DistinguishedName("CN=RustyHistorian " + Guid.NewGuid().ToString("N"));
            var trust = Pem("CERTIFICATE", Issue("root", ca, ca, issuer, true));
            foreach (string dir in new [] { "access", "config", "integration" })
                Write(Path.Combine(home, dir, "ca.pem"), trust);
            foreach (string role in new [] { "server", "operator", "tag_admin", "backup", "reader", "collector" }) {
                var folder = Path.Combine(home, role == "server" ? "config" : role == "collector" ? "integration" : "access");
                using (var key = NewKey())
                using (var rsa = new RSACng(key)) {
                    var cert = Issue(role, rsa, ca, issuer, false);
                    Write(Path.Combine(folder, role + ".pem"), Pem("CERTIFICATE", cert));
                    Write(Path.Combine(folder, role + ".key"), Pem("PRIVATE KEY", key.Export(CngKeyBlobFormat.Pkcs8PrivateBlob)));
                    if (role == "server") continue;
                    var permission = new Dictionary<string, object> { { "role", role } };
                    if (role == "reader") permission.Add("tags", Enumerable.Range(1, 4096).Select(i => i.ToString()).ToArray());
                    if (role == "collector") permission.Add("source", "1");
                    permissions.Add(new {certificate_sha256 = Hex(cert), permission});
                    if (role != "operator" && role != "collector")
                        additional.Add(new {role, certificate = role + ".pem", key = role + ".key"});
                }
            }
        }
        var config = Path.Combine(home, "config", "server.json");
        Write(config, Json.Serialize(new {
            listen = "127.0.0.1:" + port, server_certificate = "server.pem", server_key = "server.key",
            client_ca = "ca.pem", backup_directory = Path.Combine(home, "backups"), ingest_group_window_ms = 2,
            clients = permissions
        }));
        Write(Path.Combine(home, "access", "admin.json"), Json.Serialize(new {
            role = "operator", port, ca = "ca.pem", certificate = "operator.pem", key = "operator.key", additional
        }));
        Step = "Validate local authentication settings";
        Run(exe, "check-config " + Quote(config));
    }
}
