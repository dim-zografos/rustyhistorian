// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

using System;
using System.IO;

// Compiled without the MSI service entry point. Never registers a service.
internal static class SetupLab {
    public static void Main(string[] args) {
        string root = Path.GetFullPath(args[0]);
        if (Directory.Exists(root) || new DriveInfo(Path.GetPathRoot(root)).AvailableFreeSpace < 9L << 30)
            throw new InvalidOperationException("Need a fresh test directory and storage reserve");
        foreach (var dir in new [] { "config", "backups", "integration", "access" })
            Directory.CreateDirectory(Path.Combine(root,dir));
        Setup.Initialize(root, Path.Combine(root,"data"), Path.GetFullPath(args[1]), int.Parse(args[2]));
    }
}
