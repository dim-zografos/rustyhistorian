# Copyright 2026 Dimitrios Zografos
# SPDX-License-Identifier: Apache-2.0
# Render the approved assets/brand/mark.svg geometry into an uncompressed BGRA icon.
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -ReferencedAssemblies ([System.Drawing.Graphics].Assembly.Location),([System.Drawing.Color].Assembly.Location),([System.Drawing.Drawing2D.GraphicsPath].Assembly.Location),([System.ComponentModel.TypeConverter].Assembly.Location),([System.ComponentModel.Component].Assembly.Location),'System.Runtime.dll','System.Drawing.dll','System.Private.Windows.Core.dll','System.Private.Windows.GdiPlus.dll' -TypeDefinition @'
using System;
using System.IO;
using System.Drawing;
using System.Drawing.Drawing2D;
public static class Mark {
    static void Wave(Graphics g) {
        using (var p=new GraphicsPath()) {
            p.AddLine(0,44,0,13); p.AddArc(0,0,26,26,180,180); p.AddLine(26,13,26,16);
            p.AddBezier(26,16,45,16,57,29,74,29); p.AddLine(74,29,74,13); p.AddArc(74,0,26,26,180,180);
            p.AddLine(100,13,100,17); p.AddBezier(100,17,100,32,89,42.5f,74,42.5f);
            p.AddBezier(74,42.5f,55,42.5f,43.5f,29.5f,26,29.5f);
            p.AddBezier(26,29.5f,14,29.5f,5,35,0,44); p.CloseFigure();
            using (var fill=new SolidBrush(Color.FromArgb(250,249,246))) g.FillPath(fill,p);
        }
    }
    public static void Write(string path) {
        using (var b=new Bitmap(64,64))
        using (var g=Graphics.FromImage(b))
        using (var w=new BinaryWriter(File.Create(path))) {
            g.SmoothingMode=SmoothingMode.AntiAlias; g.ScaleTransform(.64f,.64f);
            using (var p=new GraphicsPath()) {
                p.AddArc(0,0,44,44,180,90); p.AddArc(56,0,44,44,270,90); p.AddArc(56,56,44,44,0,90);
                p.AddArc(0,56,44,44,90,90); p.CloseFigure();
                using (var fill=new SolidBrush(Color.FromArgb(16,19,24))) g.FillPath(fill,p);
            }
            g.TranslateTransform(84.25f,15.75f); g.ScaleTransform(-.685f,.685f);
            Wave(g);
            using (var p=new GraphicsPath()) {
                p.AddBezier(0,61.5f,0,47.5f,11,36.5f,26,36.5f);
                p.AddBezier(26,36.5f,44.5f,36.5f,56,49.5f,74,49.5f);
                p.AddBezier(74,49.5f,86,49.5f,95,44.5f,100,35);
                p.AddLine(100,35,100,38.5f); p.AddBezier(100,38.5f,100,52.5f,89,63.5f,74,63.5f);
                p.AddBezier(74,63.5f,55.5f,63.5f,44,50.5f,26,50.5f);
                p.AddBezier(26,50.5f,14,50.5f,5,55.5f,0,65); p.CloseFigure();
                using (var fill=new SolidBrush(Color.FromArgb(255,96,46))) g.FillPath(fill,p);
            }
            g.TranslateTransform(100,100); g.RotateTransform(180); Wave(g);
            w.Write(new byte[]{0,0,1,0,1,0,64,64,0,0,1,0,32,0}); w.Write(40+16384+512); w.Write(22);
            w.Write(40); w.Write(64); w.Write(128); w.Write(0x200001); w.Write(0); w.Write(16384); w.Write(new byte[16]);
            for(int y=63;y>=0;y--) for(int x=0;x<64;x++) w.Write(b.GetPixel(x,y).ToArgb());
            w.Write(new byte[512]);
        }
    }
}
'@
[Mark]::Write((Join-Path $PSScriptRoot '../../assets/brand/mark.ico'))
