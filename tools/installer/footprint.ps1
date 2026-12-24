# Writes down what is on a test machine: files, folders, registry keys and values, running programs. Taken
# before an install, after it and after the removal, tools/installer/footprint.py says what each made or left.
#   powershell -ExecutionPolicy Bypass -File footprint.ps1 -Out before.txt
# Only for a test machine, in its 64-bit PowerShell, as administrator (else other accounts' folders are missing
# in the list): on a PC in use it would read through everything. It changes nothing but <Out>.
# -Folders and -Keys: other places than the usual ones. Works with Windows 7's PowerShell 2.0.
param(
  [Parameter(Mandatory = $true)][string]$Out,
  [string[]]$Folders,
  [string[]]$Keys
)
$ErrorActionPreference = "Stop"
if (-not $Folders) {
  $users = Split-Path -Parent $env:PUBLIC
  $Folders = @($env:ProgramFiles, ${env:ProgramFiles(x86)}, $env:ProgramData, $users, "$env:windir\Tasks", "$env:windir\System32\Tasks") |
    Where-Object { $_ }
}
if (-not $Keys) { $Keys = "HKLM\SOFTWARE", "HKLM\SYSTEM\CurrentControlSet\Services", "HKU" }

# In C#: a walk of the whole registry takes PowerShell 2.0 many minutes. A link (junction, symbolic link)
# is written down and never entered.
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.IO;
using System.Text;
using Microsoft.Win32;

public class McLFootprint {
    readonly TextWriter to;
    public McLFootprint(TextWriter to) { this.to = to; }

    // One line each, its parts separated by tabs: what is in a name can't start a new one.
    void Line(params string[] parts) {
        StringBuilder line = new StringBuilder();
        for (int i = 0; i < parts.Length; i++) {
            if (i > 0) line.Append('\t');
            foreach (char c in parts[i])
                line.Append(c < ' ' ? '?' : c);
        }
        to.WriteLine(line.ToString());
    }

    public void Folder(string top) {
        Stack<string> todo = new Stack<string>();
        todo.Push(top);
        while (todo.Count > 0) {
            string here = todo.Pop();
            FileSystemInfo[] found;
            try { found = new DirectoryInfo(here).GetFileSystemInfos(); }
            catch (Exception e) { Line("unread", here, e.GetType().Name); continue; }
            foreach (FileSystemInfo f in found) {
                try {
                    bool folder = (f.Attributes & FileAttributes.Directory) != 0;
                    if ((f.Attributes & FileAttributes.ReparsePoint) != 0) Line("link", f.FullName);
                    else if (folder) { Line("folder", f.FullName); todo.Push(f.FullName); }
                    else Line("file", f.FullName, ((FileInfo)f).Length + " " + f.LastWriteTimeUtc.Ticks);
                }
                catch (Exception e) { Line("unread", Path.Combine(here, f.Name), e.GetType().Name); }
            }
        }
    }

    public void Key(string path) {
        string[] parts = path.Split(new char[] { '\\' }, 2);
        RegistryKey hive = parts[0] == "HKLM" ? Registry.LocalMachine
            : parts[0] == "HKU" ? Registry.Users
            : parts[0] == "HKCU" ? Registry.CurrentUser : null;
        if (hive == null) throw new ArgumentException("no such hive: " + path);
        Walk(parts.Length == 1 ? hive : hive.OpenSubKey(parts[1]), path);
    }

    void Walk(RegistryKey key, string path) {
        if (key == null) return;
        foreach (string name in key.GetValueNames()) {
            try {
                object data = key.GetValue(name, null, RegistryValueOptions.DoNotExpandEnvironmentNames);
                Line("value", path, name, Text(data));
            }
            catch (Exception e) { Line("unread", path + "\\" + name, e.GetType().Name); }
        }
        foreach (string name in key.GetSubKeyNames()) {
            string below = path + "\\" + name;
            Line("key", below);
            try {
                using (RegistryKey child = key.OpenSubKey(name)) Walk(child, below);
            }
            catch (Exception e) { Line("unread", below, e.GetType().Name); }
        }
    }

    static string Text(object data) {
        byte[] bytes = data as byte[];
        string[] list = data as string[];
        string text = bytes != null ? BitConverter.ToString(bytes, 0, Math.Min(bytes.Length, 64)) + " (" + bytes.Length + " bytes)"
            : list != null ? string.Join(" | ", list) : Convert.ToString(data);
        return text.Length > 400 ? text.Substring(0, 400) + "..." : text;
    }
}
'@

$file = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Out)
$to = New-Object System.IO.StreamWriter($file, $false, (New-Object System.Text.UTF8Encoding($false)))
try {
  $walk = New-Object McLFootprint($to)
  foreach ($folder in $Folders) { $walk.Folder($folder) }
  foreach ($key in $Keys) { $walk.Key($key) }
  # Their names only, never their command lines.
  Get-Process | ForEach-Object { $_.ProcessName } | Sort-Object -Unique | ForEach-Object { $to.WriteLine("program`t$_") }
  $to.WriteLine("end")
} finally { $to.Close() }
