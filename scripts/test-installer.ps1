# Installs, updates and removes Nod in a throwaway folder. Run scripts\installer.ps1 first.
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$programs = Join-Path $root 'target\release'
$entry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{8CF83A6D-6D0B-44DC-85AC-D23A1E065F70}_is1'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Nod.lnk'
$desktop = Join-Path ([Environment]::GetFolderPath('Desktop')) 'Nod.lnk'
if ((Test-Path $entry) -or (Test-Path $shortcut) -or (Test-Path $desktop)) { throw 'Nod is installed for real here, and this test would replace its entries. Remove it first.' }

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public sealed class Desk : IDisposable {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct Startup {
        public int cb; public string reserved, desktop, title;
        public int x, y, width, height, columns, rows, fill, flags;
        public short show, reserved2; public IntPtr reserved3, input, output, error;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct Made { public IntPtr process, thread; public int pid, tid; }
    delegate bool Each(IntPtr window, IntPtr param);

    [DllImport("user32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern IntPtr CreateDesktopW(string name, IntPtr device, IntPtr mode, int flags, uint access, IntPtr security);
    [DllImport("user32")] static extern bool CloseDesktop(IntPtr desktop);
    [DllImport("user32")] static extern bool EnumDesktopWindows(IntPtr desktop, Each each, IntPtr param);
    [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr window, StringBuilder text, int size);
    [DllImport("user32")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32")] static extern int GetWindowThreadProcessId(IntPtr window, out int pid);
    [DllImport("user32")] static extern bool EnumChildWindows(IntPtr window, Each each, IntPtr param);
    [DllImport("user32")] static extern bool SetThreadDesktop(IntPtr desktop);
    [DllImport("user32")] static extern bool PostMessageW(IntPtr window, int message, IntPtr a, IntPtr b);
    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CreateProcessW(string program, StringBuilder line, IntPtr a, IntPtr b, bool inherit, int flags,
        IntPtr environment, string folder, ref Startup startup, out Made made);
    [DllImport("kernel32")] static extern int WaitForSingleObject(IntPtr handle, int ms);
    [DllImport("kernel32")] static extern bool GetExitCodeProcess(IntPtr process, out int code);
    [DllImport("kernel32")] static extern bool CloseHandle(IntPtr handle);

    readonly string name = "NodInstaller" + System.Diagnostics.Process.GetCurrentProcess().Id;
    readonly IntPtr desktop;

    public Desk() {
        desktop = CreateDesktopW(name, IntPtr.Zero, IntPtr.Zero, 0, 0x10000000, IntPtr.Zero);
        if (desktop == IntPtr.Zero) throw new Win32Exception();
    }

    // Presses the button with that text in a window of this desktop, once it shows.
    void Press(string button, int seconds) {
        SetThreadDesktop(desktop);
        for (var end = DateTime.Now.AddSeconds(seconds); DateTime.Now < end; Thread.Sleep(100)) {
            var found = IntPtr.Zero;
            Each look = (window, param) => {
                var text = new StringBuilder(50);
                GetWindowTextW(window, text, 50);
                if (IsWindowVisible(window) && text.ToString() == button) found = window;
                return true;
            };
            EnumDesktopWindows(desktop, (window, param) => EnumChildWindows(window, look, param) || true, IntPtr.Zero);
            if (found == IntPtr.Zero) continue;
            PostMessageW(found, 0xF5, IntPtr.Zero, IntPtr.Zero); // BM_CLICK
            return;
        }
    }

    // The exit code, or null when it was still running after that many seconds.
    public int? Run(string line, int seconds, params string[] buttons) {
        var startup = new Startup { desktop = name };
        startup.cb = Marshal.SizeOf(startup);
        Made made;
        if (!CreateProcessW(null, new StringBuilder(line), IntPtr.Zero, IntPtr.Zero, false, 0, IntPtr.Zero, null, ref startup, out made))
            throw new Win32Exception();
        new Thread(() => { foreach (var button in buttons) Press(button, seconds); }) { IsBackground = true }.Start();
        int code = 0;
        bool ended = WaitForSingleObject(made.process, seconds * 1000) == 0 && GetExitCodeProcess(made.process, out code);
        CloseHandle(made.thread);
        CloseHandle(made.process);
        return ended ? code : (int?)null;
    }

    // "process id: title" of each window that shows.
    public string[] Windows() {
        var found = new List<string>();
        EnumDesktopWindows(desktop, (window, param) => {
            var text = new StringBuilder(200);
            int pid;
            GetWindowThreadProcessId(window, out pid);
            if (IsWindowVisible(window) && GetWindowTextW(window, text, 200) > 0) found.Add(pid + ": " + text);
            return true;
        }, IntPtr.Zero);
        return found.ToArray();
    }

    public void Dispose() { CloseDesktop(desktop); }
}
'@

$place = Join-Path ([IO.Path]::GetTempPath()) "Nod installer test $PID"
$app = Join-Path $place 'Programs\Nod'
$settings = Join-Path $place 'settings'
New-Item -ItemType Directory $settings | Out-Null
$kept = $env:NOD_HOME, $env:GIT_CONFIG_GLOBAL, $env:GIT_CONFIG_NOSYSTEM, $env:PATH
$env:NOD_HOME = $settings
$env:GIT_CONFIG_GLOBAL = Join-Path $place 'gitconfig'
$env:GIT_CONFIG_NOSYSTEM = '1'

$script:failed = 0
function Check([string]$what, $ok, $detail) {
    if ($ok) { "  ok      $what" } else { "  FAILED  $what $detail"; $script:failed++ }
}
function Wait-Until([scriptblock]$test, [int]$seconds = 20) {
    for ($end = (Get-Date).AddSeconds($seconds); (Get-Date) -lt $end; Start-Sleep -Milliseconds 200) { if (& $test) { return $true } }
    $false
}
function Get-Running { Get-Process -Name nod, nod-sign -ErrorAction Ignore | Where-Object { $_.Path -and (Split-Path $_.Path) -eq $app } }
function Get-NodWindow { $pids = @(Get-Running | ForEach-Object Id); $desk.Windows() | Where-Object { $pids -contains [int]($_ -split ':')[0] } }
function Get-Git { (git config --global --list) -join "`n" }
function Get-Settings { Get-ChildItem $settings -File | Sort-Object Name | ForEach-Object { "$($_.Name) $((Get-FileHash $_.FullName).Hash)" } | Out-String }
function Test-Same([string]$name) { (Get-FileHash "$app\$name").Hash -eq (Get-FileHash "$programs\$name").Hash }

$desk = New-Object Desk
try {
    & (Join-Path $PSScriptRoot 'installer.ps1') -NoBuild -Version 0.0.1 -Destination "$place\old" | Out-Null
    & (Join-Path $PSScriptRoot 'installer.ps1') -NoBuild -Version 0.0.2 -Destination "$place\new" | Out-Null
    $old, $new = foreach ($folder in 'old', 'new') { (Get-Item "$place\$folder\*.exe").FullName }
    git config --global user.name Someone
    git config --global user.email me@example.com
    git config --global user.signingkey ABC
    git config --global commit.gpgsign false
    $before = Get-Git

    'Install'
    $code = $desk.Run("`"$old`" /DIR=`"$app`" /LOG=`"$place\install.log`"", 30, 'Add a desktop shortcut', 'Install')
    Check 'one press of Install is enough' ($code -eq 0) "code $code; open windows: $($desk.Windows() -join ', ')"
    if ($code -ne 0) { throw 'Nod was not installed, so there is nothing more to test.' }
    Check 'the programs are there' ((Test-Same nod.exe) -and (Test-Same nod-sign.exe) -and (Test-Path "$app\vcruntime140.dll"))
    Check 'the licences are there' ((Get-ChildItem "$app\licences" -ErrorAction Ignore).Count -eq 5)
    Check 'the Start menu and the desktop have Nod' ((Test-Path $shortcut) -and (Test-Path $desktop))
    Check 'Windows lists it as version 0.0.1' ((Get-ItemProperty $entry -ErrorAction Ignore).DisplayVersion -eq '0.0.1')
    Check 'Nod opened' (Wait-Until { Get-NodWindow })
    Check 'git was not touched' ((Get-Git) -eq $before)

    'Update, while Nod is open and a program waits for nod-sign'
    Start-Process ssh-keygen -ArgumentList "-q -t ecdsa -N """" -f ""$place\key""" -NoNewWindow -Wait
    if (-not (Test-Path "$place\key.pub")) { throw 'ssh-keygen made no key' }
    $line = ((Get-Content "$place\key.pub") -split ' ')[0..1] -join ' '
    Set-Content "$settings\devices.toml" "phones = []`n`n[pc]`nname = `"Test PC`"`nsign = `"$line`""
    $said = & "$app\nod.exe" install 2>&1
    Check 'nod install points git at the new folder' ((git config --global gpg.ssh.program) -eq "$app\nod-sign.exe".Replace('\', '/')) $said
    # Another namespace than git's, so nod-sign passes it on to ssh-keygen, which waits for input.
    $signer, $elsewhere = foreach ($folder in $app, $programs) {
        $start = New-Object Diagnostics.ProcessStartInfo "$folder\nod-sign.exe".Replace('\', '/'), "-Y sign -n test -f `"$place\key`""
        $start.RedirectStandardInput = $start.RedirectStandardOutput = $start.RedirectStandardError = $true
        $start.UseShellExecute = $false
        [Diagnostics.Process]::Start($start)
    }
    $ran = @(Get-Running | ForEach-Object Id)
    Check 'both run' ($ran.Count -eq 2) "$($ran.Count) running"
    $on = Get-Git
    $files = Get-Settings
    $code = $desk.Run("`"$new`" /LOG=`"$place\update.log`"", 30, 'Update')
    Check 'one press of Update is enough' ($code -eq 0) "code $code; open windows: $($desk.Windows() -join ', ')"
    Check 'a copy of Nod in another folder was left alone' (-not $elsewhere.HasExited)
    $signer, $elsewhere | ForEach-Object { $_.StandardInput.Close() }
    $now = @(Get-Running | ForEach-Object Id)
    Check 'the old ones were closed' (-not ($ran | Where-Object { $now -contains $_ }))
    Check 'it went to the same folder, as version 0.0.2' ((Get-ItemProperty $entry).DisplayVersion -eq '0.0.2' -and (Get-ItemProperty $entry).InstallLocation.TrimEnd('\') -eq $app)
    Check 'the new Nod opened' (Wait-Until { Get-NodWindow })
    Check 'its settings are the same' ((Get-Settings) -eq $files)
    Check 'git still points at Nod' ((Get-Git) -eq $on)

    'Update without a window, as winget does'
    $code = $desk.Run("`"$new`" /VERYSILENT /SUPPRESSMSGBOXES /LOG=`"$place\silent.log`"", 30)
    Check 'it finished' ($code -eq 0) "code $code; open windows: $($desk.Windows() -join ', ')"
    Check 'the programs are there' ((Test-Same nod.exe) -and (Test-Same nod-sign.exe))
    Check 'it opened nothing' (-not (Get-Running))

    'Update from inside Nod'
    $code = $desk.Run("`"$new`" /SILENT /NORESTART /reopen=yes /LOG=`"$place\inside.log`"", 30)
    Check 'it finished without a press' ($code -eq 0) "code $code; open windows: $($desk.Windows() -join ', ')"
    Check 'Nod opened again' (Wait-Until { Get-NodWindow })

    'Uninstall, when git cannot be put back'
    $uninstall = "`"$app\unins000.exe`" /VERYSILENT /SUPPRESSMSGBOXES"
    $env:PATH = "$env:SystemRoot\System32"
    $code = $desk.Run("$uninstall /LOG=`"$place\stopped.log`"", 60)
    $env:PATH = $kept[3]
    Check 'it stops, and Nod stays' ($code -ne 0 -and (Test-Same nod.exe) -and (Test-Same nod-sign.exe) -and (Test-Path $entry)) "code $code"
    Check 'it says why' (Select-String "$place\stopped.log" -Pattern 'Git was not put back: .*running git')
    Check 'git still points at Nod' ((Get-Git) -eq $on)

    'Uninstall'
    $code = $desk.Run("$uninstall /LOG=`"$place\uninstall.log`"", 30)
    Check 'it finished' ($code -eq 0) "code $code"
    Check 'git is as it was before Nod' ((Get-Git) -eq $before) (Get-Git)
    Check 'the programs are gone' (Wait-Until { -not (Test-Path $app) }) "$(Get-ChildItem $app -ErrorAction Ignore)"
    Check 'nothing of it runs' (-not (Get-Running))
    Check 'the Start menu, the desktop and Windows forgot it' (-not ((Test-Path $shortcut) -or (Test-Path $desktop) -or (Test-Path $entry)))
    Check 'the settings are kept' (Test-Path "$settings\devices.toml")
} finally {
    $env:PATH = $kept[3]
    # Only what this test installed, in case it stopped halfway.
    if (Test-Path "$app\unins000.exe") {
        $env:NOD_HOME = $settings
        $desk.Run("`"$app\unins000.exe`" /VERYSILENT /SUPPRESSMSGBOXES", 60) | Out-Null
    }
    Get-Running | Stop-Process -Force
    Get-CimInstance Win32_Process -Filter "Name LIKE 'Nod-windows-%'" | Where-Object { $_.CommandLine -like "*$place*" } |
        ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction Ignore }
    $env:NOD_HOME, $env:GIT_CONFIG_GLOBAL, $env:GIT_CONFIG_NOSYSTEM = $kept[0..2]
    $desk.Dispose()
}
if ($script:failed) { "$($script:failed) failed. The logs are in $place"; exit 1 }
Remove-Item $place -Recurse -Force
'Everything passed.'
