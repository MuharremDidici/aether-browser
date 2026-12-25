<#
.SYNOPSIS
    Automated Real-Window Windows UI E2E & Regression Gate for Aether Browser (PRD-01 FR-3).

.DESCRIPTION
    Launches aether-browser.exe against a strictly isolated temporary profile directory
    (--data-dir + AETHER_DATA_DIR), verifies cold window visibility latency, real Win32
    top-bar empty-space double-click maximize/restore (IsZoomed), SetWindowPos resize
    stability, sidebar bounds (when toggled), idle RAM/process ceilings across the spawned
    process tree, and clean teardown without ever touching %APPDATA%\AetherBrowser or
    Program Files.

    Compatible with both Windows PowerShell 5.1 and PowerShell 7+.
#>
[CmdletBinding()]
param(
    [string]$ExePath = 'target\release\aether-browser.exe',
    [string]$OutJson = 'out\ui-e2e-report.json',
    [int]$MaxBootMs = 2500,
    [int]$SettleMs = 6000,
    [int]$MaxProcs = 10,
    [double]$MaxHostWsMb = 75,
    [double]$MaxTotalWsMb = 475,
    [double]$MaxTotalPrivMb = 0,
    [switch]$KeepTempProfile,
    [switch]$SkipSidebarProbe,
    [switch]$DryRun
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# Ensure WinForms & UIAutomation assemblies are loaded in both PS 5.1 and PS 7+
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

$Win32Source = @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

namespace AetherUiE2E
{
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT
    {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct POINT
    {
        public int X;
        public int Y;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct MOUSEINPUT
    {
        public int dx;
        public int dy;
        public uint mouseData;
        public uint dwFlags;
        public uint time;
        public IntPtr dwExtraInfo;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct KEYBDINPUT
    {
        public ushort wVk;
        public ushort wScan;
        public uint dwFlags;
        public uint time;
        public IntPtr dwExtraInfo;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct HARDWAREINPUT
    {
        public uint uMsg;
        public ushort wParamL;
        public ushort wParamH;
    }

    [StructLayout(LayoutKind.Explicit)]
    public struct INPUTUNION
    {
        [FieldOffset(0)] public MOUSEINPUT mi;
        [FieldOffset(0)] public KEYBDINPUT ki;
        [FieldOffset(0)] public HARDWAREINPUT hi;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct INPUT
    {
        public uint type;
        public INPUTUNION u;
    }

    public static class Win32
    {
        public const int SW_RESTORE = 9;
        public const uint WM_CLOSE = 0x0010;
        public const uint SWP_NOZORDER = 0x0004;
        public const uint SWP_NOACTIVATE = 0x0010;
        public const uint INPUT_MOUSE = 0;
        public const uint INPUT_KEYBOARD = 1;
        public const uint MOUSEEVENTF_LEFTDOWN = 0x0002;
        public const uint MOUSEEVENTF_LEFTUP = 0x0004;
        public const uint KEYEVENTF_KEYUP = 0x0002;
        public const ushort VK_CONTROL = 0x11;
        public const ushort VK_B = 0x42;

        public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

        [DllImport("user32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);

        [DllImport("user32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        public static extern bool IsWindow(IntPtr hWnd);

        [DllImport("user32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        public static extern bool IsWindowVisible(IntPtr hWnd);

        [DllImport("user32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        public static extern bool IsZoomed(IntPtr hWnd);

        [DllImport("user32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        public static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);

        [DllImport("user32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        public static extern bool GetClientRect(IntPtr hWnd, out RECT lpRect);

        [DllImport("user32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        public static extern bool SetForegroundWindow(IntPtr hWnd);

        [DllImport("user32.dll")]
        public static extern IntPtr WindowFromPoint(POINT pt);

        [DllImport("user32.dll")]
        public static extern IntPtr GetAncestor(IntPtr hWnd, uint gaFlags);

        [DllImport("user32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);

        [DllImport("user32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        public static extern bool SetWindowPos(
            IntPtr hWnd, IntPtr hWndInsertAfter, int X, int Y, int cx, int cy, uint uFlags);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        public static extern int GetWindowText(IntPtr hWnd, StringBuilder lpString, int nMaxCount);

        [DllImport("user32.dll")]
        public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);

        [DllImport("user32.dll")]
        public static extern uint GetDoubleClickTime();

        [DllImport("user32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        public static extern bool SetCursorPos(int X, int Y);

        [DllImport("user32.dll", SetLastError = true)]
        public static extern uint SendInput(uint nInputs, INPUT[] pInputs, int cbSize);

        [DllImport("user32.dll")]
        public static extern void mouse_event(uint dwFlags, int dx, int dy, uint dwData, UIntPtr dwExtraInfo);

        [DllImport("user32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        public static extern bool PostMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);

        [DllImport("user32.dll")]
        public static extern uint GetDpiForWindow(IntPtr hWnd);

        public static IntPtr FindPrimaryVisibleWindow(uint pid)
        {
            IntPtr found = IntPtr.Zero;
            EnumWindows(delegate(IntPtr hWnd, IntPtr lParam)
            {
                uint winPid = 0;
                GetWindowThreadProcessId(hWnd, out winPid);
                if (winPid != pid || !IsWindowVisible(hWnd))
                {
                    return true;
                }
                RECT rc;
                if (!GetWindowRect(hWnd, out rc))
                {
                    return true;
                }
                int w = rc.Right - rc.Left;
                int h = rc.Bottom - rc.Top;
                if (w < 200 || h < 200)
                {
                    return true;
                }
                StringBuilder sb = new StringBuilder(512);
                GetWindowText(hWnd, sb, sb.Capacity);
                string title = sb.ToString();
                if (title.IndexOf("Aether Browser", StringComparison.OrdinalIgnoreCase) >= 0 ||
                    title.IndexOf("New Tab", StringComparison.OrdinalIgnoreCase) >= 0)
                {
                    found = hWnd;
                    return false;
                }
                if (found == IntPtr.Zero && !string.IsNullOrWhiteSpace(title))
                {
                    found = hWnd;
                }
                return true;
            }, IntPtr.Zero);
            return found;
        }

        public static string GetTitle(IntPtr hWnd)
        {
            StringBuilder sb = new StringBuilder(512);
            GetWindowText(hWnd, sb, sb.Capacity);
            return sb.ToString();
        }

        public static void BringToFront(IntPtr hWnd)
        {
            const uint flags = 0x0001 | 0x0002 | 0x0040; // SWP_NOSIZE | SWP_NOMOVE | SWP_SHOWWINDOW
            SetWindowPos(hWnd, new IntPtr(-1), 0, 0, 0, 0, flags); // HWND_TOPMOST
            SetWindowPos(hWnd, new IntPtr(-2), 0, 0, 0, 0, flags); // HWND_NOTOPMOST
            SetForegroundWindow(hWnd);
        }

        public static bool IsPointOnWindow(IntPtr hWnd, int screenX, int screenY)
        {
            POINT pt;
            pt.X = screenX;
            pt.Y = screenY;
            IntPtr hit = WindowFromPoint(pt);
            if (hit == IntPtr.Zero) return false;
            IntPtr root = GetAncestor(hit, 2); // GA_ROOT
            return root == hWnd || hit == hWnd;
        }

        public static uint SendDoubleClick(int screenX, int screenY)
        {
            SetCursorPos(screenX, screenY);
            System.Threading.Thread.Sleep(40);
            mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, UIntPtr.Zero);
            mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, UIntPtr.Zero);
            System.Threading.Thread.Sleep(45);
            mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, UIntPtr.Zero);
            mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, UIntPtr.Zero);
            return 4;
        }

        public static uint SendCtrlB()
        {
            INPUT[] inputs = new INPUT[4];
            inputs[0].type = INPUT_KEYBOARD;
            inputs[0].u.ki.wVk = VK_CONTROL;
            inputs[1].type = INPUT_KEYBOARD;
            inputs[1].u.ki.wVk = VK_B;
            inputs[2].type = INPUT_KEYBOARD;
            inputs[2].u.ki.wVk = VK_B;
            inputs[2].u.ki.dwFlags = KEYEVENTF_KEYUP;
            inputs[3].type = INPUT_KEYBOARD;
            inputs[3].u.ki.wVk = VK_CONTROL;
            inputs[3].u.ki.dwFlags = KEYEVENTF_KEYUP;
            return SendInput(4, inputs, Marshal.SizeOf(typeof(INPUT)));
        }
    }
}
'@

if (-not ([System.Management.Automation.PSTypeName]'AetherUiE2E.Win32').Type) {
    Add-Type -TypeDefinition $Win32Source -Language CSharp
}

function Resolve-RepoPath {
    param([string]$InputPath, [string]$RepoRoot)
    if ([System.IO.Path]::IsPathRooted($InputPath)) {
        return [System.IO.Path]::GetFullPath($InputPath)
    }
    return [System.IO.Path]::GetFullPath((Join-Path $RepoRoot $InputPath))
}

function Get-ProtectedPathSnapshot {
    param([string]$PathToCheck)
    if (-not (Test-Path -LiteralPath $PathToCheck)) {
        return [ordered]@{
            path = $PathToCheck
            exists = $false
            lastWriteUtc = $null
            itemCount = 0
        }
    }
    $item = Get-Item -LiteralPath $PathToCheck -Force
    $children = @(Get-ChildItem -LiteralPath $PathToCheck -Force -ErrorAction SilentlyContinue)
    return [ordered]@{
        path = $PathToCheck
        exists = $true
        lastWriteUtc = $item.LastWriteTimeUtc.ToString('o')
        itemCount = $children.Count
    }
}

function Get-ScopedProcessTree {
    param(
        [int]$RootPid,
        [datetime]$RootStartTimeUtc
    )
    $allProcs = @(Get-CimInstance -ClassName Win32_Process -ErrorAction SilentlyContinue)
    $byId = @{}
    $childrenByParent = @{}
    foreach ($p in $allProcs) {
        $pidVal = [int]$p.ProcessId
        $ppidVal = [int]$p.ParentProcessId
        $byId[$pidVal] = $p
        if (-not $childrenByParent.ContainsKey($ppidVal)) {
            $childrenByParent[$ppidVal] = New-Object System.Collections.Generic.List[int]
        }
        [void]$childrenByParent[$ppidVal].Add($pidVal)
    }

    $visited = New-Object 'System.Collections.Generic.HashSet[int]'
    $queue = New-Object 'System.Collections.Generic.Queue[int]'
    if ($byId.ContainsKey($RootPid)) {
        [void]$visited.Add($RootPid)
        [void]$queue.Enqueue($RootPid)
    }

    while ($queue.Count -gt 0) {
        $cur = $queue.Dequeue()
        if ($childrenByParent.ContainsKey($cur)) {
            foreach ($childPid in $childrenByParent[$cur]) {
                if (-not $visited.Contains($childPid) -and $byId.ContainsKey($childPid)) {
                    $childProc = $byId[$childPid]
                    $childCreatedOk = $true
                    if ($null -ne $childProc.CreationDate) {
                        $childStartUtc = ([datetime]$childProc.CreationDate).ToUniversalTime()
                        if ($childStartUtc -lt $RootStartTimeUtc.AddSeconds(-2)) {
                            $childCreatedOk = $false
                        }
                    }
                    if ($childCreatedOk) {
                        [void]$visited.Add($childPid)
                        [void]$queue.Enqueue($childPid)
                    }
                }
            }
        }
    }

    $result = New-Object System.Collections.Generic.List[object]
    foreach ($procPid in $visited) {
        $p = $byId[$procPid]
        $wsMb = [math]::Round(([double]$p.WorkingSetSize / 1MB), 2)
        $privMb = [math]::Round(([double]$p.PrivatePageCount / 1MB), 2)
        [void]$result.Add([PSCustomObject]@{
            pid = $procPid
            parentPid = [int]$p.ParentProcessId
            name = [string]$p.Name
            workingSetMb = $wsMb
            privateBytesMb = $privMb
        })
    }
    return $result.ToArray()
}

function Stop-ScopedProcessTree {
    param(
        [int]$RootPid,
        [datetime]$RootStartTimeUtc,
        [int[]]$KnownPids = @()
    )
    $tree = @(Get-ScopedProcessTree -RootPid $RootPid -RootStartTimeUtc $RootStartTimeUtc)
    $targetPids = New-Object 'System.Collections.Generic.HashSet[int]'
    foreach ($item in $tree) {
        [void]$targetPids.Add([int]$item.pid)
    }
    foreach ($kpid in $KnownPids) {
        if ($kpid -gt 0) {
            try {
                $kp = Get-Process -Id $kpid -ErrorAction SilentlyContinue
                if ($null -ne $kp -and $kp.StartTime.ToUniversalTime() -ge $RootStartTimeUtc.AddSeconds(-2)) {
                    [void]$targetPids.Add($kpid)
                }
            } catch {
                # ignore exited PID
            }
        }
    }
    foreach ($tpid in $targetPids) {
        try {
            Stop-Process -Id $tpid -Force -ErrorAction SilentlyContinue
        } catch {
            # ignore already-exited PIDs
        }
    }
    Start-Sleep -Milliseconds 350
    $alive = 0
    foreach ($tpid in $targetPids) {
        try {
            $rem = Get-Process -Id $tpid -ErrorAction SilentlyContinue
            if ($null -ne $rem -and $rem.StartTime.ToUniversalTime() -ge $RootStartTimeUtc.AddSeconds(-2)) {
                $alive++
            }
        } catch {
            # exited
        }
    }
    return $alive
}

function Get-TopBarInteractiveRects {
    param(
        [IntPtr]$Hwnd,
        [AetherUiE2E.RECT]$WinRect,
        [double]$DpiScale
    )
    $captionBandH = [int][math]::Round(52 * $DpiScale)
    $blocked = New-Object System.Collections.Generic.List[object]
    try {
        $rootEl = [System.Windows.Automation.AutomationElement]::FromHandle($Hwnd)
        if ($null -ne $rootEl) {
            $cond = [System.Windows.Automation.Condition]::TrueCondition
            $allEls = $rootEl.FindAll([System.Windows.Automation.TreeScope]::Descendants, $cond)
            foreach ($el in $allEls) {
                $rect = $el.Current.BoundingRectangle
                if ([double]::IsInfinity($rect.Width) -or [double]::IsInfinity($rect.Height) -or $rect.Width -le 0 -or $rect.Height -le 0) {
                    continue
                }
                if ($rect.Top -lt ($WinRect.Top + $captionBandH) -and $rect.Bottom -gt $WinRect.Top) {
                    $ctrlType = $el.Current.ControlType
                    $isInteractive = (
                        $ctrlType -eq [System.Windows.Automation.ControlType]::Button -or
                        $ctrlType -eq [System.Windows.Automation.ControlType]::Edit -or
                        $ctrlType -eq [System.Windows.Automation.ControlType]::ComboBox -or
                        $ctrlType -eq [System.Windows.Automation.ControlType]::TabItem -or
                        $ctrlType -eq [System.Windows.Automation.ControlType]::Hyperlink -or
                        $ctrlType -eq [System.Windows.Automation.ControlType]::MenuItem
                    )
                    if ($isInteractive) {
                        [void]$blocked.Add([PSCustomObject]@{
                            left = [int][math]::Floor($rect.Left) - 2
                            right = [int][math]::Ceiling($rect.Right) + 2
                            top = [int][math]::Floor($rect.Top)
                            bottom = [int][math]::Ceiling($rect.Bottom)
                            height = [double]$rect.Height
                            ctrlType = [string]$el.Current.ControlType.ProgrammaticName
                            name = [string]$el.Current.Name
                        })
                    }
                }
            }
        }
    } catch {
        # Fallback if UIA provider is transiently busy
    }
    return $blocked.ToArray()
}

function Get-SafeTopBarDoubleClickPoint {
    param(
        [IntPtr]$Hwnd,
        [AetherUiE2E.RECT]$WinRect,
        [double]$DpiScale
    )
    $winW = $WinRect.Right - $WinRect.Left
    $winH = $WinRect.Bottom - $WinRect.Top

    $blockedIntervals = @(Get-TopBarInteractiveRects -Hwnd $Hwnd -WinRect $WinRect -DpiScale $DpiScale)

    # Compute vertical midpoint of top-bar controls (adapts automatically to 32px AuraCaptionBar vs 50px UnifiedIslandBar)
    $centerYs = New-Object System.Collections.Generic.List[int]
    foreach ($iv in $blockedIntervals) {
        if ($iv.height -ge (14 * $DpiScale) -and $iv.height -le (38 * $DpiScale)) {
            [void]$centerYs.Add([int][math]::Round(($iv.top + $iv.bottom) / 2.0))
        }
    }
    if ($centerYs.Count -gt 0) {
        $sortedYs = @($centerYs | Sort-Object)
        $safeY = [int]$sortedYs[[int][math]::Floor($sortedYs.Count / 2)]
    } else {
        $safeY = $WinRect.Top + [int][math]::Round(24 * $DpiScale)
    }
    if ($safeY -ge ($WinRect.Top + $winH)) {
        $safeY = $WinRect.Top + 12
    }

    # Scan across the caption bar excluding outer 120px left and 180px right window controls,
    # and pick the midpoint of the widest unobstructed horizontal gap at $safeY.
    $scanLeft = $WinRect.Left + [int][math]::Round(120 * $DpiScale)
    $scanRight = $WinRect.Right - [int][math]::Round(180 * $DpiScale)
    if ($scanRight -le $scanLeft) {
        $scanLeft = $WinRect.Left + [int][math]::Round($winW * 0.35)
        $scanRight = $WinRect.Left + [int][math]::Round($winW * 0.75)
    }

    $bestStart = -1
    $bestEnd = -1
    $curStart = -1
    for ($x = $scanLeft; $x -le $scanRight; $x += 2) {
        $isBlocked = $false
        foreach ($iv in $blockedIntervals) {
            if ($x -ge $iv.left -and $x -le $iv.right -and $safeY -ge ($iv.top - 2) -and $safeY -le ($iv.bottom + 2)) {
                $isBlocked = $true
                break
            }
        }
        if (-not $isBlocked) {
            if ($curStart -lt 0) { $curStart = $x }
            if (($x - $curStart) -gt ($bestEnd - $bestStart)) {
                $bestStart = $curStart
                $bestEnd = $x
            }
        } else {
            $curStart = -1
        }
    }

    if ($bestStart -ge 0 -and ($bestEnd - $bestStart) -ge 8) {
        $midX = [int][math]::Round(($bestStart + $bestEnd) / 2.0)
        return [ordered]@{
            x = $midX
            y = $safeY
            gapWidth = ($bestEnd - $bestStart)
            uiaInteractiveCount = $blockedIntervals.Count
            strategy = 'uia-widest-gap'
        }
    }

    # Fallback: 62% of width at $safeY
    $fallbackX = $WinRect.Left + [int][math]::Round($winW * 0.62)
    return [ordered]@{
        x = $fallbackX
        y = $safeY
        gapWidth = 0
        uiaInteractiveCount = $blockedIntervals.Count
        strategy = 'geometric-fallback'
    }
}

$RepoRoot = [System.IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$ResolvedExePath = Resolve-RepoPath -InputPath $ExePath -RepoRoot $RepoRoot
$ResolvedOutJson = Resolve-RepoPath -InputPath $OutJson -RepoRoot $RepoRoot

$TempRoot = [System.IO.Path]::GetFullPath([System.IO.Path]::GetTempPath())
$RunGuid = [guid]::NewGuid().ToString('N')
$TempProfileDir = Join-Path $TempRoot ("aether-ui-e2e-" + $RunGuid)

# Snapshot protected host directories (read-only) to prove zero host profile/install mutation
$ProtectedAppData = Join-Path $env:APPDATA 'AetherBrowser'
$ProtectedLocalAppData = Join-Path $env:LOCALAPPDATA 'AetherBrowser'
$ProtectedProgramFiles = 'C:\Program Files\Aether Browser'
$ProtectedSnapshotBefore = [ordered]@{
    appData = Get-ProtectedPathSnapshot -PathToCheck $ProtectedAppData
    localAppData = Get-ProtectedPathSnapshot -PathToCheck $ProtectedLocalAppData
    programFiles = Get-ProtectedPathSnapshot -PathToCheck $ProtectedProgramFiles
}

$Checks = New-Object System.Collections.Generic.List[object]
function Add-Check {
    param([string]$Name, [bool]$Passed, [string]$Detail, [System.Collections.IDictionary]$Metrics = @{})
    [void]$Checks.Add([ordered]@{
        name = $Name
        passed = $Passed
        detail = $Detail
        metrics = $Metrics
    })
}

$ExeExists = Test-Path -LiteralPath $ResolvedExePath -PathType Leaf
$ExeSha256 = $null
if ($ExeExists) {
    $ExeSha256 = (Get-FileHash -LiteralPath $ResolvedExePath -Algorithm SHA256).Hash.ToLowerInvariant()
}

$Report = [ordered]@{
    schemaVersion = 1
    timestampUtc = (Get-Date).ToUniversalTime().ToString('o')
    dryRun = [bool]$DryRun
    exePath = $ResolvedExePath
    exeExists = $ExeExists
    exeSha256 = $ExeSha256
    tempProfileDir = $TempProfileDir
    thresholds = [ordered]@{
        maxBootMs = $MaxBootMs
        settleMs = $SettleMs
        maxProcs = $MaxProcs
        maxHostWsMb = $MaxHostWsMb
        maxTotalWsMb = $MaxTotalWsMb
        maxTotalPrivMb = $MaxTotalPrivMb
    }
    protectedPathsBefore = $ProtectedSnapshotBefore
    protectedPathsAfter = $null
    protectedPathsUntouched = $false
    bootVisibleMs = $null
    hwndVisibleMs = $null
    chromeInteractiveMs = $null
    doubleClick = $null
    resize = $null
    sidebar = $null
    idleFootprint = $null
    teardown = $null
    checks = @()
    passed = $false
}

if (-not $ExeExists) {
    Add-Check -Name 'binary_exists' -Passed $false -Detail "Executable not found: $ResolvedExePath"
    $Report.checks = $Checks.ToArray()
    $Report.protectedPathsAfter = $ProtectedSnapshotBefore
    $Report.protectedPathsUntouched = $true
    $OutDir = Split-Path -Parent $ResolvedOutJson
    if (-not (Test-Path -LiteralPath $OutDir)) {
        New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
    }
    $Report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $ResolvedOutJson -Encoding UTF8
    Write-Error "Executable not found: $ResolvedExePath"
    exit 1
}

Add-Check -Name 'binary_exists' -Passed $true -Detail "Resolved $ResolvedExePath" -Metrics @{ sha256 = $ExeSha256 }

if ($DryRun) {
    Add-Check -Name 'isolation_plan' -Passed $true -Detail "Dry-run validated temp profile path $TempProfileDir and protected path invariants"
    $Report.protectedPathsAfter = [ordered]@{
        appData = Get-ProtectedPathSnapshot -PathToCheck $ProtectedAppData
        localAppData = Get-ProtectedPathSnapshot -PathToCheck $ProtectedLocalAppData
        programFiles = Get-ProtectedPathSnapshot -PathToCheck $ProtectedProgramFiles
    }
    $Report.protectedPathsUntouched = $true
    $Report.checks = $Checks.ToArray()
    $Report.passed = $true
    $OutDir = Split-Path -Parent $ResolvedOutJson
    if (-not (Test-Path -LiteralPath $OutDir)) {
        New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
    }
    $Report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $ResolvedOutJson -Encoding UTF8
    Write-Output "DRY-RUN PASS: binary=$ResolvedExePath sha256=$ExeSha256 report=$ResolvedOutJson"
    exit 0
}

$LaunchedProc = $null
$LaunchedPid = 0
$LaunchedStartUtc = (Get-Date).ToUniversalTime()
$TrackedPids = New-Object 'System.Collections.Generic.List[int]'
$Hwnd = [IntPtr]::Zero
$GateFailed = $false

try {
    New-Item -ItemType Directory -Path $TempProfileDir -Force | Out-Null

    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $ResolvedExePath
    $psi.Arguments = "--data-dir `"$TempProfileDir`" aether://newtab"
    $psi.WorkingDirectory = Split-Path -Parent $ResolvedExePath
    $psi.UseShellExecute = $false
    $psi.EnvironmentVariables['AETHER_DATA_DIR'] = $TempProfileDir

    $bootWatch = [System.Diagnostics.Stopwatch]::StartNew()
    $LaunchedProc = [System.Diagnostics.Process]::Start($psi)
    if ($null -eq $LaunchedProc) {
        throw "Failed to start process: $ResolvedExePath"
    }
    $LaunchedPid = [int]$LaunchedProc.Id
    try {
        $LaunchedStartUtc = $LaunchedProc.StartTime.ToUniversalTime()
    } catch {
        $LaunchedStartUtc = (Get-Date).ToUniversalTime()
    }

    # 1. Cold window visible latency
    $pollBudgetMs = [math]::Max(10000, $MaxBootMs * 3)
    while ($bootWatch.ElapsedMilliseconds -lt $pollBudgetMs) {
        if ($LaunchedProc.HasExited) {
            throw "Browser exited prematurely during startup with exit code $($LaunchedProc.ExitCode)"
        }
        $candidate = [AetherUiE2E.Win32]::FindPrimaryVisibleWindow([uint32]$LaunchedPid)
        if ($candidate -ne [IntPtr]::Zero) {
            $Hwnd = $candidate
            break
        }
        Start-Sleep -Milliseconds 25
    }
    $hwndVisibleMs = [math]::Round($bootWatch.Elapsed.TotalMilliseconds, 1)
    $Report.hwndVisibleMs = $hwndVisibleMs
    $Report.bootVisibleMs = $hwndVisibleMs

    if ($Hwnd -eq [IntPtr]::Zero) {
        $bootWatch.Stop()
        Add-Check -Name 'cold_window_visible' -Passed $false -Detail "No visible HWND detected within $pollBudgetMs ms" -Metrics @{ bootVisibleMs = $hwndVisibleMs; hwndVisibleMs = $hwndVisibleMs }
        throw "No visible HWND detected for PID $LaunchedPid"
    }

    # Allow WebView2 chrome & UIA tree to finish mounting interactive elements and measure true interactive readiness
    $dpi = [AetherUiE2E.Win32]::GetDpiForWindow($Hwnd)
    $dpiScale = if ($dpi -gt 0) { [double]$dpi / 96.0 } else { 1.0 }
    $chromeInteractive = $false
    $uiaDeadline = (Get-Date).AddMilliseconds(5000)
    while ((Get-Date) -lt $uiaDeadline) {
        $probeRect = New-Object AetherUiE2E.RECT
        [void][AetherUiE2E.Win32]::GetWindowRect($Hwnd, [ref]$probeRect)
        $probeInteractive = @(Get-TopBarInteractiveRects -Hwnd $Hwnd -WinRect $probeRect -DpiScale $dpiScale)
        if ($probeInteractive.Count -ge 4) {
            $chromeInteractive = $true
            break
        }
        Start-Sleep -Milliseconds 150
    }
    $bootWatch.Stop()
    $chromeInteractiveMs = [math]::Round($bootWatch.Elapsed.TotalMilliseconds, 1)
    $Report.chromeInteractiveMs = $chromeInteractiveMs
    $bootOk = ($hwndVisibleMs -le $MaxBootMs) -and $chromeInteractive
    $winTitle = [AetherUiE2E.Win32]::GetTitle($Hwnd)
    Add-Check -Name 'cold_window_visible' -Passed $bootOk -Detail "HWND=$([int64]$Hwnd) title='$winTitle' hwndVisible=${hwndVisibleMs}ms chromeInteractive=${chromeInteractiveMs}ms (ready=$chromeInteractive, budget <= $MaxBootMs ms)" -Metrics @{
        bootVisibleMs = $hwndVisibleMs
        hwndVisibleMs = $hwndVisibleMs
        chromeInteractiveMs = $chromeInteractiveMs
        chromeInteractive = $chromeInteractive
        maxBootMs = $MaxBootMs
        hwnd = [int64]$Hwnd
        title = $winTitle
    }
    Start-Sleep -Milliseconds 300

    [void][AetherUiE2E.Win32]::BringToFront($Hwnd)
    Start-Sleep -Milliseconds 250

    # Ensure window starts in restored (un-maximized) state
    if ([AetherUiE2E.Win32]::IsZoomed($Hwnd)) {
        [void][AetherUiE2E.Win32]::ShowWindow($Hwnd, [AetherUiE2E.Win32]::SW_RESTORE)
        Start-Sleep -Milliseconds 300
    }

    $preMaxRect = New-Object AetherUiE2E.RECT
    [void][AetherUiE2E.Win32]::GetWindowRect($Hwnd, [ref]$preMaxRect)
    $preW = $preMaxRect.Right - $preMaxRect.Left
    $preH = $preMaxRect.Bottom - $preMaxRect.Top
    $initialZoomed = [AetherUiE2E.Win32]::IsZoomed($Hwnd)

    # 2. Top-bar empty-space double-click maximize & restore
    $clickPt = Get-SafeTopBarDoubleClickPoint -Hwnd $Hwnd -WinRect $preMaxRect -DpiScale $dpiScale
    $clickPtOnWindow = [AetherUiE2E.Win32]::IsPointOnWindow($Hwnd, [int]$clickPt.x, [int]$clickPt.y)
    $sentMax = [AetherUiE2E.Win32]::SendDoubleClick([int]$clickPt.x, [int]$clickPt.y)

    $maxDeadline = (Get-Date).AddMilliseconds(1500)
    $zoomedAfterFirst = $false
    while ((Get-Date) -lt $maxDeadline) {
        if ([AetherUiE2E.Win32]::IsZoomed($Hwnd)) {
            $zoomedAfterFirst = $true
            break
        }
        Start-Sleep -Milliseconds 40
    }
    Start-Sleep -Milliseconds 150
    $maxRect = New-Object AetherUiE2E.RECT
    [void][AetherUiE2E.Win32]::GetWindowRect($Hwnd, [ref]$maxRect)
    $maxW = $maxRect.Right - $maxRect.Left
    $maxH = $maxRect.Bottom - $maxRect.Top
    $workArea = [System.Windows.Forms.Screen]::FromHandle($Hwnd).WorkingArea

    # Second double-click in the same top-bar empty region (recompute safe coordinate on maximized rect)
    [void][AetherUiE2E.Win32]::BringToFront($Hwnd)
    Start-Sleep -Milliseconds 100
    $restoreClickPt = Get-SafeTopBarDoubleClickPoint -Hwnd $Hwnd -WinRect $maxRect -DpiScale $dpiScale
    $restorePtOnWindow = [AetherUiE2E.Win32]::IsPointOnWindow($Hwnd, [int]$restoreClickPt.x, [int]$restoreClickPt.y)
    $sentRestore = [AetherUiE2E.Win32]::SendDoubleClick([int]$restoreClickPt.x, [int]$restoreClickPt.y)

    $restoreDeadline = (Get-Date).AddMilliseconds(1500)
    $zoomedAfterSecond = $true
    while ((Get-Date) -lt $restoreDeadline) {
        if (-not [AetherUiE2E.Win32]::IsZoomed($Hwnd)) {
            $zoomedAfterSecond = $false
            break
        }
        Start-Sleep -Milliseconds 40
    }
    Start-Sleep -Milliseconds 150
    $restoredRect = New-Object AetherUiE2E.RECT
    [void][AetherUiE2E.Win32]::GetWindowRect($Hwnd, [ref]$restoredRect)
    $restoredW = $restoredRect.Right - $restoredRect.Left
    $restoredH = $restoredRect.Bottom - $restoredRect.Top

    $dblTol = [int][math]::Ceiling(8 * $dpiScale)
    $sizeRestoredOk = ([math]::Abs($restoredW - $preW) -le $dblTol) -and ([math]::Abs($restoredH - $preH) -le $dblTol)
    $dblOk = (-not $initialZoomed) -and $zoomedAfterFirst -and (-not $zoomedAfterSecond) -and $sizeRestoredOk

    $Report.doubleClick = [ordered]@{
        dpiScale = [math]::Round($dpiScale, 2)
        initialZoomed = $initialZoomed
        maximizeClick = $clickPt
        maximizePointOnWindow = $clickPtOnWindow
        sendInputMaxEvents = $sentMax
        zoomedAfterFirst = $zoomedAfterFirst
        maximizedSize = [ordered]@{ width = $maxW; height = $maxH }
        monitorWorkArea = [ordered]@{ width = $workArea.Width; height = $workArea.Height }
        restoreClick = $restoreClickPt
        restorePointOnWindow = $restorePtOnWindow
        sendInputRestoreEvents = $sentRestore
        zoomedAfterSecond = $zoomedAfterSecond
        preSize = [ordered]@{ width = $preW; height = $preH }
        restoredSize = [ordered]@{ width = $restoredW; height = $restoredH }
        sizeRestoredOk = $sizeRestoredOk
    }
    Add-Check -Name 'topbar_double_click_maximize_restore' -Passed $dblOk -Detail "initial=$initialZoomed -> after1st=$zoomedAfterFirst (${maxW}x${maxH}) -> after2nd=$zoomedAfterSecond (${restoredW}x${restoredH}, pre=${preW}x${preH})" -Metrics $Report.doubleClick

    # 3. Window resize stability check (SetWindowPos)
    $targetResizeW = [math]::Max(860, $preW - 140)
    $targetResizeH = [math]::Max(600, $preH - 100)
    if ($targetResizeW -eq $preW) { $targetResizeW = $preW - 80 }
    if ($targetResizeH -eq $preH) { $targetResizeH = $preH - 60 }

    $swpFlags = [AetherUiE2E.Win32]::SWP_NOZORDER -bor [AetherUiE2E.Win32]::SWP_NOACTIVATE
    $resizeCallOk = [AetherUiE2E.Win32]::SetWindowPos($Hwnd, [IntPtr]::Zero, $restoredRect.Left, $restoredRect.Top, $targetResizeW, $targetResizeH, $swpFlags)
    Start-Sleep -Milliseconds 350

    $resizedRect = New-Object AetherUiE2E.RECT
    [void][AetherUiE2E.Win32]::GetWindowRect($Hwnd, [ref]$resizedRect)
    $resizedW = $resizedRect.Right - $resizedRect.Left
    $resizedH = $resizedRect.Bottom - $resizedRect.Top
    $stillVisible = [AetherUiE2E.Win32]::IsWindow($Hwnd) -and [AetherUiE2E.Win32]::IsWindowVisible($Hwnd)
    $resizeMatched = ([math]::Abs($resizedW - $targetResizeW) -le 8) -and ([math]::Abs($resizedH - $targetResizeH) -le 8)
    $aboveMinBounds = ($resizedW -ge 640) -and ($resizedH -ge 480)
    $resizeOk = $resizeCallOk -and $stillVisible -and $resizeMatched -and $aboveMinBounds

    # Restore original window size
    [void][AetherUiE2E.Win32]::SetWindowPos($Hwnd, [IntPtr]::Zero, $restoredRect.Left, $restoredRect.Top, $preW, $preH, $swpFlags)
    Start-Sleep -Milliseconds 250

    $Report.resize = [ordered]@{
        targetWidth = $targetResizeW
        targetHeight = $targetResizeH
        actualWidth = $resizedW
        actualHeight = $resizedH
        stillVisible = $stillVisible
        resizeMatched = $resizeMatched
        aboveMinBounds = $aboveMinBounds
    }
    Add-Check -Name 'window_resize_stability' -Passed $resizeOk -Detail "SetWindowPos(${targetResizeW}x${targetResizeH}) -> actual ${resizedW}x${resizedH}, visible=$stillVisible" -Metrics $Report.resize

    # 3b. UIA Sidebar bounds probe (Ctrl+B toggle; fails closed unless -SkipSidebarProbe is passed)
    $sidebarResult = [ordered]@{
        probed = $false
        skipped = [bool]$SkipSidebarProbe
        opened = $false
        widthPx = $null
        withinBounds = $null
        closedCleanly = $false
        error = $null
    }
    if (-not $SkipSidebarProbe) {
        try {
            [void][AetherUiE2E.Win32]::BringToFront($Hwnd)
            Start-Sleep -Milliseconds 150
            [void][AetherUiE2E.Win32]::SendCtrlB()
            Start-Sleep -Milliseconds 600
            $rootEl = [System.Windows.Automation.AutomationElement]::FromHandle($Hwnd)
            if ($null -ne $rootEl) {
                $curRect = New-Object AetherUiE2E.RECT
                [void][AetherUiE2E.Win32]::GetWindowRect($Hwnd, [ref]$curRect)
                $allEls = $rootEl.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
                $sidebarResult.probed = $true
                foreach ($el in $allEls) {
                    $sr = $el.Current.BoundingRectangle
                    if ([double]::IsInfinity($sr.Width) -or [double]::IsInfinity($sr.Height) -or $sr.Width -le 0 -or $sr.Height -le 0) {
                        continue
                    }
                    $swLogical = [math]::Round($sr.Width / $dpiScale, 1)
                    $shLogical = [math]::Round($sr.Height / $dpiScale, 1)
                    if ($sr.Top -gt ($curRect.Top + [int](45 * $dpiScale)) -and
                        $swLogical -ge 200 -and $swLogical -le 700 -and
                        $shLogical -ge 300 -and
                        $sr.Right -ge ($curRect.Right - [int](100 * $dpiScale))) {
                        $sidebarResult.opened = $true
                        $sidebarResult.widthPx = $swLogical
                        $sidebarResult.withinBounds = ($swLogical -ge 280 -and $swLogical -le 560)
                        break
                    }
                }
            }
            [void][AetherUiE2E.Win32]::SendCtrlB()
            Start-Sleep -Milliseconds 350
            $sidebarResult.closedCleanly = [AetherUiE2E.Win32]::IsWindowVisible($Hwnd)
        } catch {
            $sidebarResult.error = $_.Exception.Message
        }
    }
    $Report.sidebar = $sidebarResult
    if ($SkipSidebarProbe) {
        Add-Check -Name 'sidebar_bounds' -Passed $true -Detail "Sidebar probe explicitly skipped via -SkipSidebarProbe" -Metrics $sidebarResult
    } elseif ($sidebarResult.opened) {
        Add-Check -Name 'sidebar_bounds' -Passed ([bool]$sidebarResult.withinBounds -and $sidebarResult.closedCleanly) -Detail "Sidebar width=$($sidebarResult.widthPx)px (expected 280..560)" -Metrics $sidebarResult
    } else {
        $errSuffix = if ($sidebarResult.error) { " (error: $($sidebarResult.error))" } else { "" }
        Add-Check -Name 'sidebar_bounds' -Passed $false -Detail "Ctrl+B sidebar did not open or UIA landmark was not exposed$errSuffix (pass -SkipSidebarProbe to opt out)" -Metrics $sidebarResult
    }

    # 3c. UIA Omnibox and Tab Creation control probe
    $chromeControlsResult = [ordered]@{
        probed = $false
        omniboxFound = $false
        omniboxName = $null
        newTabFound = $false
        newTabName = $null
        error = $null
    }
    try {
        $rootElControls = [System.Windows.Automation.AutomationElement]::FromHandle($Hwnd)
        if ($null -ne $rootElControls) {
            $chromeRect = New-Object AetherUiE2E.RECT
            [void][AetherUiE2E.Win32]::GetWindowRect($Hwnd, [ref]$chromeRect)
            $chromeBandBottom = $chromeRect.Top + [int][math]::Round(140 * $dpiScale)
            $elsControls = $rootElControls.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
            $chromeControlsResult.probed = $true
            foreach ($el in $elsControls) {
                $er = $el.Current.BoundingRectangle
                if ([double]::IsInfinity($er.Width) -or [double]::IsInfinity($er.Height) -or $er.Width -le 0 -or $er.Height -le 0) {
                    continue
                }
                if ($er.Top -gt $chromeBandBottom) {
                    continue
                }
                $ct = $el.Current.ControlType
                $nm = [string]$el.Current.Name
                if (-not $chromeControlsResult.omniboxFound -and
                    ($ct -eq [System.Windows.Automation.ControlType]::Edit -or $ct -eq [System.Windows.Automation.ControlType]::ComboBox) -and
                    $nm -match '(?i)(search|url|omnibox|address|ara|suchen|rechercher|buscar)') {
                    $chromeControlsResult.omniboxFound = $true
                    $chromeControlsResult.omniboxName = $nm
                }
                if (-not $chromeControlsResult.newTabFound -and
                    $ct -eq [System.Windows.Automation.ControlType]::Button -and
                    $nm -match '(?i)(new\s*tab|yeni\s*sekme|neuer\s*tab|nouvel\s*onglet|nueva\s*pesta)') {
                    $chromeControlsResult.newTabFound = $true
                    $chromeControlsResult.newTabName = $nm
                }
            }
        }
    } catch {
        $chromeControlsResult.error = $_.Exception.Message
    }
    $Report.chromeControls = $chromeControlsResult
    $controlsOk = $chromeControlsResult.omniboxFound -and $chromeControlsResult.newTabFound
    Add-Check -Name 'chrome_omnibox_and_newtab_controls' -Passed $controlsOk -Detail "omniboxFound=$($chromeControlsResult.omniboxFound) ('$($chromeControlsResult.omniboxName)'), newTabFound=$($chromeControlsResult.newTabFound) ('$($chromeControlsResult.newTabName)')" -Metrics $chromeControlsResult

    # 4. Settled idle total working set & process count across parent + child WebView2 PIDs
    Start-Sleep -Milliseconds $SettleMs
    $procTree = @(Get-ScopedProcessTree -RootPid $LaunchedPid -RootStartTimeUtc $LaunchedStartUtc)
    $procCount = $procTree.Count
    $hostWsMb = 0.0
    $totalWsSum = 0.0
    $totalPrivSum = 0.0
    foreach ($procEntry in $procTree) {
        [void]$TrackedPids.Add([int]$procEntry.pid)
        $totalWsSum += [double]$procEntry.workingSetMb
        $totalPrivSum += [double]$procEntry.privateBytesMb
        if ([int]$procEntry.pid -eq $LaunchedPid) {
            $hostWsMb = [double]$procEntry.workingSetMb
        }
    }
    $totalWsMb = [math]::Round($totalWsSum, 2)
    $totalPrivMb = [math]::Round($totalPrivSum, 2)

    $privOk = ($MaxTotalPrivMb -le 0) -or ($totalPrivMb -le $MaxTotalPrivMb)
    $footprintOk = (
        ($procCount -ge 1) -and
        ($procCount -le $MaxProcs) -and
        ($hostWsMb -le $MaxHostWsMb) -and
        ($totalWsMb -le $MaxTotalWsMb) -and
        $privOk
    )

    $Report.idleFootprint = [ordered]@{
        processCount = $procCount
        hostWorkingSetMb = $hostWsMb
        totalWorkingSetMb = $totalWsMb
        totalPrivateBytesMb = $totalPrivMb
        processes = $procTree
    }
    $privDetail = if ($MaxTotalPrivMb -gt 0) { "totalPriv=${totalPrivMb}MB (<=${MaxTotalPrivMb}MB)" } else { "totalPriv=${totalPrivMb}MB (telemetry)" }
    Add-Check -Name 'idle_footprint_ceilings' -Passed $footprintOk -Detail "procs=$procCount (<=$MaxProcs), hostWS=${hostWsMb}MB (<=${MaxHostWsMb}MB), totalWS=${totalWsMb}MB (<=${MaxTotalWsMb}MB), $privDetail" -Metrics @{
        processCount = $procCount
        hostWorkingSetMb = $hostWsMb
        totalWorkingSetMb = $totalWsMb
        totalPrivateBytesMb = $totalPrivMb
    }

    # 5. Clean teardown & lock/sentinel verification
    [void][AetherUiE2E.Win32]::PostMessage($Hwnd, [AetherUiE2E.Win32]::WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
    $cleanExited = $LaunchedProc.WaitForExit(5000)
    $exitCode = if ($cleanExited) { [int]$LaunchedProc.ExitCode } else { -1 }

    Start-Sleep -Milliseconds 350
    $sentinelPath = Join-Path $TempProfileDir 'session.active'
    $lockPath = Join-Path $TempProfileDir 'profile.lock'
    $sentinelRemoved = -not (Test-Path -LiteralPath $sentinelPath)
    $lockReleased = $true
    if (Test-Path -LiteralPath $lockPath) {
        try {
            $fs = [System.IO.File]::Open($lockPath, [System.IO.FileMode]::Open, [System.IO.FileAccess]::ReadWrite, [System.IO.FileShare]::None)
            $fs.Close()
            $fs.Dispose()
        } catch {
            $lockReleased = $false
        }
    }

    # Wait briefly for known child WebView2 processes to finish exiting after WM_CLOSE
    $childDrainDeadline = (Get-Date).AddMilliseconds(2500)
    $leftoverAfterClose = 0
    while ((Get-Date) -lt $childDrainDeadline) {
        $stillRunning = 0
        foreach ($tpid in $TrackedPids) {
            try {
                $tp = Get-Process -Id $tpid -ErrorAction SilentlyContinue
                if ($null -ne $tp -and $tp.StartTime.ToUniversalTime() -ge $LaunchedStartUtc.AddSeconds(-2)) {
                    $stillRunning++
                }
            } catch {
                # exited
            }
        }
        $leftoverAfterClose = $stillRunning
        if ($stillRunning -eq 0) {
            break
        }
        Start-Sleep -Milliseconds 150
    }
    $teardownOk = $cleanExited -and ($exitCode -eq 0) -and $sentinelRemoved -and $lockReleased -and ($leftoverAfterClose -eq 0)

    $Report.teardown = [ordered]@{
        cleanExited = $cleanExited
        exitCode = $exitCode
        sessionActiveRemoved = $sentinelRemoved
        profileLockReleased = $lockReleased
        leftoverProcessCount = $leftoverAfterClose
    }
    Add-Check -Name 'clean_teardown' -Passed $teardownOk -Detail "cleanExited=$cleanExited exitCode=$exitCode sessionActiveRemoved=$sentinelRemoved profileLockReleased=$lockReleased leftovers=$leftoverAfterClose" -Metrics $Report.teardown
}
catch {
    $GateFailed = $true
    Add-Check -Name 'unexpected_exception' -Passed $false -Detail $_.Exception.Message
}
finally {
    if ($LaunchedPid -gt 0) {
        $remainingCount = Stop-ScopedProcessTree -RootPid $LaunchedPid -RootStartTimeUtc $LaunchedStartUtc -KnownPids $TrackedPids.ToArray()
        if ($remainingCount -gt 0) {
            Add-Check -Name 'orphan_cleanup' -Passed $false -Detail "Failed to clean $remainingCount child process(es) for PID $LaunchedPid"
        }
    }

    if (-not $KeepTempProfile) {
        $expectedPrefix = Join-Path $TempRoot 'aether-ui-e2e-'
        if ($TempProfileDir.StartsWith($expectedPrefix, [System.StringComparison]::OrdinalIgnoreCase) -and (Test-Path -LiteralPath $TempProfileDir)) {
            for ($rmAttempt = 0; $rmAttempt -lt 6; $rmAttempt++) {
                Remove-Item -LiteralPath $TempProfileDir -Recurse -Force -ErrorAction SilentlyContinue
                if (-not (Test-Path -LiteralPath $TempProfileDir)) {
                    break
                }
                Start-Sleep -Milliseconds 250
            }
            if (Test-Path -LiteralPath $TempProfileDir) {
                Add-Check -Name 'temp_profile_cleanup' -Passed $false -Detail "Failed to remove temporary profile dir: $TempProfileDir"
            }
        }
    }

    $ProtectedSnapshotAfter = [ordered]@{
        appData = Get-ProtectedPathSnapshot -PathToCheck $ProtectedAppData
        localAppData = Get-ProtectedPathSnapshot -PathToCheck $ProtectedLocalAppData
        programFiles = Get-ProtectedPathSnapshot -PathToCheck $ProtectedProgramFiles
    }
    $Report.protectedPathsAfter = $ProtectedSnapshotAfter

    $untouched = (
        ($ProtectedSnapshotBefore.appData.exists -eq $ProtectedSnapshotAfter.appData.exists) -and
        ($ProtectedSnapshotBefore.appData.lastWriteUtc -eq $ProtectedSnapshotAfter.appData.lastWriteUtc) -and
        ($ProtectedSnapshotBefore.appData.itemCount -eq $ProtectedSnapshotAfter.appData.itemCount) -and
        ($ProtectedSnapshotBefore.localAppData.exists -eq $ProtectedSnapshotAfter.localAppData.exists) -and
        ($ProtectedSnapshotBefore.localAppData.lastWriteUtc -eq $ProtectedSnapshotAfter.localAppData.lastWriteUtc) -and
        ($ProtectedSnapshotBefore.localAppData.itemCount -eq $ProtectedSnapshotAfter.localAppData.itemCount) -and
        ($ProtectedSnapshotBefore.programFiles.exists -eq $ProtectedSnapshotAfter.programFiles.exists) -and
        ($ProtectedSnapshotBefore.programFiles.lastWriteUtc -eq $ProtectedSnapshotAfter.programFiles.lastWriteUtc) -and
        ($ProtectedSnapshotBefore.programFiles.itemCount -eq $ProtectedSnapshotAfter.programFiles.itemCount)
    )
    $Report.protectedPathsUntouched = $untouched
    Add-Check -Name 'host_profile_isolation' -Passed $untouched -Detail "AppData/LocalAppData/ProgramFiles snapshots unchanged=$untouched"

    $allPassed = (-not $GateFailed)
    foreach ($chk in $Checks) {
        if (-not [bool]$chk.passed) {
            $allPassed = $false
            break
        }
    }
    $Report.checks = $Checks.ToArray()
    $Report.passed = $allPassed

    $OutDir = Split-Path -Parent $ResolvedOutJson
    if (-not (Test-Path -LiteralPath $OutDir)) {
        New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
    }
    $Report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $ResolvedOutJson -Encoding UTF8
}

$statusWord = if ($Report.passed) { 'PASS' } else { 'FAIL' }
Write-Output ("AETHER UI E2E GATE: {0} | hwndVisible={1}ms | chromeInteractive={2}ms | report={3}" -f $statusWord, $Report.hwndVisibleMs, $Report.chromeInteractiveMs, $ResolvedOutJson)
foreach ($c in $Report.checks) {
    $mark = if ($c.passed) { '[PASS]' } else { '[FAIL]' }
    Write-Output ("  {0} {1}: {2}" -f $mark, $c.name, $c.detail)
}

if (-not $Report.passed) {
    exit 1
}
exit 0
