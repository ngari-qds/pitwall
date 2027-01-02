# Called only after interactive full-removal confirmation.
$ErrorActionPreference = 'Stop'

function Assert-LocalDirectory([string] $Path) {
    if ($Path -notmatch '^[A-Za-z]:[\\/]') { throw "Unsupported data location: $Path" }
    $directory = [IO.DirectoryInfo]::new($Path)
    for ($entry = $directory; $entry; $entry = $entry.Parent) {
        if ($entry.Exists -and ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Remove the linked location manually: $Path"
        }
    }
    if (!$directory.Parent) { throw "Cannot remove a drive root: $Path" }
    return $directory.FullName
}

function Remove-LocalEntry([IO.FileSystemInfo] $Entry) {
    if ($Entry -is [IO.DirectoryInfo]) {
        if (!($Entry.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            foreach ($child in $Entry.GetFileSystemInfos()) { Remove-LocalEntry $child }
        }
        # A non-recursive delete removes the junction itself without touching its target.
        $Entry.Delete()
    } else {
        if (!($Entry.Attributes -band [IO.FileAttributes]::ReparsePoint)) { $Entry.IsReadOnly = $false }
        $Entry.Delete()
    }
}

function Clear-PitwallCredentials {
    Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;

public static class PitwallCredentialCleanup {
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool CredEnumerate(string filter, int flags, out int count, out IntPtr credentials);
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool CredDelete(string target, int type, int flags);
    [DllImport("advapi32.dll")]
    private static extern void CredFree(IntPtr credentials);

    [StructLayout(LayoutKind.Sequential)]
    private struct CredentialHeader {
        public int Flags;
        public int Type;
        public IntPtr Target;
    }

    public static void Remove() {
        int count;
        IntPtr credentials;
        if (!CredEnumerate(null, 0, out count, out credentials)) {
            int error = Marshal.GetLastWin32Error();
            if (error != 1168) throw new Win32Exception(error);
            return;
        }
        string[] services = { "pitwall.brain", "pitwall.brain.token", "pitwall.device",
                              "pitwall.ai", "pitwall.openfigi", "pitwall.owner" };
        try {
            for (int i = 0; i < count; i++) {
                var header = (CredentialHeader)Marshal.PtrToStructure(
                    Marshal.ReadIntPtr(credentials, i * IntPtr.Size), typeof(CredentialHeader));
                if (header.Type != 1) continue;
                string target = Marshal.PtrToStringUni(header.Target);
                foreach (string service in services) {
                    if (target == null || !target.EndsWith("." + service, StringComparison.OrdinalIgnoreCase)) continue;
                    if (!CredDelete(target, header.Type, 0)) {
                        int error = Marshal.GetLastWin32Error();
                        if (error != 1168) throw new Win32Exception(error);
                    }
                    break;
                }
            }
        } finally {
            CredFree(credentials);
        }
    }
}
'@
    [PitwallCredentialCleanup]::Remove()
}

function Remove-PitwallData {
    $defaultHome = Assert-LocalDirectory (Join-Path $env:APPDATA 'Pitwall')
    $roots = @($defaultHome,
        (Assert-LocalDirectory (Join-Path $env:APPDATA 'app.pitwall.desktop')),
        (Assert-LocalDirectory (Join-Path $env:LOCALAPPDATA 'app.pitwall.desktop')))
    $pointer = Join-Path $defaultHome 'location.txt'
    $alternateHomes = @($env:PITWALL_HOME)
    if (Test-Path -LiteralPath $pointer -PathType Leaf) {
        $pointerEntry = Get-Item -LiteralPath $pointer -Force
        if ($pointerEntry.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw 'The Pitwall data-location file is a link. Check the relocated data folder manually.'
        }
        $alternateHomes += (Get-Content -LiteralPath $pointer -Raw).Trim()
    }
    $knownEntries = @('accounts', 'session', 'exports', 'logs', 'install-id', 'license.txt',
        'license-signing.key', 'license.seen', 'license-control.txt', 'license-control.at',
        'license-register.json', 'control.txt', 'owner-checkin-url')
    $retries = @()
    foreach ($path in ($alternateHomes | Where-Object { $_ } | Select-Object -Unique)) {
        $alternate = Assert-LocalDirectory $path
        if ($roots -contains $alternate -or ![IO.Directory]::Exists($alternate)) { continue }
        foreach ($root in $roots) {
            if ($root.StartsWith($alternate.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase)) {
                throw "The relocated folder contains a standard Pitwall data location: $alternate"
            }
        }
        # A relocated path can be shared with other files. Require a Pitwall marker
        # and remove only the entries Pitwall owns.
        $entries = [IO.DirectoryInfo]::new($alternate).GetFileSystemInfos()
        $marker = $entries | Where-Object {
            $_.Name -in @('install-id', 'license.seen', 'license-signing.key') -and $_ -is [IO.FileInfo] -and
            !($_.Attributes -band [IO.FileAttributes]::ReparsePoint)
        }
        $owned = @($entries | Where-Object Name -In $knownEntries)
        if (!$marker -and $owned.Count) { throw "Could not confirm the relocated Pitwall folder: $alternate" }
        # Delete the ownership markers last so a partial cleanup can be retried.
        $retries += @($owned | Sort-Object { $_.Name -in @('install-id', 'license.seen', 'license-signing.key') })
    }
    Clear-PitwallCredentials
    foreach ($entry in $retries) { Remove-LocalEntry $entry }
    foreach ($root in $roots) {
        if ([IO.Directory]::Exists($root)) { Remove-LocalEntry ([IO.DirectoryInfo]::new($root)) }
    }
}

if ($MyInvocation.InvocationName -ne '.') {
    try {
        Remove-PitwallData
        exit 0
    } catch {
        Write-Output $_.Exception.Message
        exit 1
    }
}
