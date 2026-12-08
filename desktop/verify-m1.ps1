param(
  [string]$ExePath = "$PSScriptRoot\src-tauri\target\debug\yishu-pulse-desktop.exe"
)

# M1 系统壳验证：WorkerW 嵌入、热键卡片、单实例、Claude 自检（需 YISHU_TEST_CLAUDE=1）
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing

Add-Type @"
using System;
using System.Collections.Generic;
using System.Text;
using System.Runtime.InteropServices;

public class M1Win32 {
  public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc cb, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr hWnd, StringBuilder sb, int max);
  [DllImport("user32.dll")] public static extern int GetClassName(IntPtr hWnd, StringBuilder sb, int max);
  [DllImport("user32.dll")] public static extern IntPtr GetParent(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
  [DllImport("user32.dll")] public static extern void keybd_event(byte bVk, byte bScan, uint dwFlags, UIntPtr dwExtraInfo);

  public const byte VK_SHIFT = 0x10;
  public const byte VK_MENU = 0x12;
  public const byte VK_Y = 0x59;
  public const uint KEYEVENTF_KEYUP = 0x0002;

  public class WinInfo {
    public IntPtr Hwnd;
    public string Title;
    public string ClassName;
    public IntPtr Parent;
    public string ParentClass;
    public bool Visible;
  }

  public static WinInfo[] GetWindowsByPid(uint pid) {
    var list = new List<WinInfo>();
    EnumWindows((h, l) => {
      uint p;
      GetWindowThreadProcessId(h, out p);
      if (p == pid) {
        var title = new StringBuilder(512);
        GetWindowText(h, title, 512);
        var cls = new StringBuilder(256);
        GetClassName(h, cls, 256);
        IntPtr parent = GetParent(h);
        string pcls = "";
        if (parent != IntPtr.Zero) {
          var pb = new StringBuilder(256);
          GetClassName(parent, pb, 256);
          pcls = pb.ToString();
        }
        list.Add(new WinInfo { Hwnd = h, Title = title.ToString(), ClassName = cls.ToString(), Parent = parent, ParentClass = pcls, Visible = IsWindowVisible(h) });
      }
      return true;
    }, IntPtr.Zero);
    return list.ToArray();
  }

  public static void SendHotkey() {
    keybd_event(VK_SHIFT, 0, 0, UIntPtr.Zero);
    keybd_event(VK_MENU, 0, 0, UIntPtr.Zero);
    keybd_event(VK_Y, 0, 0, UIntPtr.Zero);
    System.Threading.Thread.Sleep(80);
    keybd_event(VK_Y, 0, KEYEVENTF_KEYUP, UIntPtr.Zero);
    keybd_event(VK_MENU, 0, KEYEVENTF_KEYUP, UIntPtr.Zero);
    keybd_event(VK_SHIFT, 0, KEYEVENTF_KEYUP, UIntPtr.Zero);
  }
}
"@

$root = Split-Path $PSScriptRoot -Parent
$logPath = Join-Path $root 'logs\desktop.log'
$results = [ordered]@{}

Write-Host '== 1. 等待 yishu-pulse-desktop 进程 =='
$proc = $null
for ($i = 0; $i -lt 120; $i++) {
  $proc = Get-Process -Name 'yishu-pulse-desktop' -ErrorAction SilentlyContinue | Sort-Object StartTime -Descending | Select-Object -First 1
  if ($proc) { break }
  Start-Sleep -Milliseconds 500
}
if (-not $proc) { throw 'yishu-pulse-desktop 未启动，请先运行 pnpm tauri dev' }
Write-Host "PID = $($proc.Id)"

$marker = "pid $($proc.Id)]"
$attachLine = $null
for ($i = 0; $i -lt 40; $i++) {
  if (Test-Path $logPath) {
    $attachLine = Get-Content $logPath -Encoding UTF8 | Select-String 'attach: ok=true' | Where-Object { $_.Line.Contains($marker) } | Select-Object -Last 1
  }
  if ($attachLine) { break }
  Start-Sleep -Milliseconds 500
}

Write-Host ''
Write-Host '== 2. A1 跨进程检查 WorkerW 父窗口 =='
if ($attachLine -and $attachLine.Line -match 'hwnd=0x([0-9a-fA-F]+) workerw=0x([0-9a-fA-F]+)') {
  $childH = [IntPtr][Convert]::ToInt64($Matches[1], 16)
  $wwH = [IntPtr][Convert]::ToInt64($Matches[2], 16)
  $realParent = [M1Win32]::GetParent($childH)
  $cls = New-Object System.Text.StringBuilder 128
  [void][M1Win32]::GetClassName($realParent, $cls, 128)
  Write-Host ("壁纸hwnd=0x{0:X} 日志workerw=0x{1:X} 实际父=0x{2:X} 父类={3}" -f $childH.ToInt64(), $wwH.ToInt64(), $realParent.ToInt64(), $cls)
  $results['A1 WorkerW 嵌入'] = ($realParent.ToInt64() -eq $wwH.ToInt64() -and $cls.ToString() -eq 'WorkerW')
} else {
  Write-Host '日志中没有本 PID 的 attach 行'
  $results['A1 WorkerW 嵌入'] = $false
}

Write-Host ''
Write-Host '== 3. B1 热键 Alt+Shift+Y 切换卡片 =='
$winsBefore = [M1Win32]::GetWindowsByPid([uint32]$proc.Id)
$cardBefore = $winsBefore | Where-Object { $_.Title -eq 'Yishu Card' } | Select-Object -First 1
$wasVisible = [bool]($cardBefore -and $cardBefore.Visible)
[M1Win32]::SendHotkey()
Start-Sleep -Milliseconds 1500
$winsAfter = [M1Win32]::GetWindowsByPid([uint32]$proc.Id)
$cardAfter = $winsAfter | Where-Object { $_.Title -eq 'Yishu Card' } | Select-Object -First 1
$results['B1 热键切换卡片'] = [bool]($cardAfter -and ($cardAfter.Visible -ne $wasVisible))
Write-Host "切换前可见=$wasVisible 切换后可见=$($cardAfter.Visible)"

if ($cardAfter -and $cardAfter.Visible) {
  [M1Win32]::SendHotkey()
  Start-Sleep -Milliseconds 800
}

Write-Host ''
Write-Host '== 4. C1 单实例 =='
if (Test-Path $ExePath) {
  $p2 = Start-Process -FilePath $ExePath -PassThru
  Start-Sleep -Seconds 3
  $p2.Refresh()
  $wins3 = [M1Win32]::GetWindowsByPid([uint32]$proc.Id)
  $card3 = $wins3 | Where-Object { $_.Title -eq 'Yishu Card' } | Select-Object -First 1
  $cardVisible = [bool]($card3 -and $card3.Visible)
  Write-Host "第二实例已退出=$($p2.HasExited)；卡片可见=$cardVisible"
  $results['C1 单实例'] = [bool]($p2.HasExited -and $cardVisible)
  if ($cardVisible) { [M1Win32]::SendHotkey(); Start-Sleep -Milliseconds 500 }
} else {
  Write-Host "找不到 exe: $ExePath"
  $results['C1 单实例'] = $false
}

Write-Host ''
Write-Host '== 5. D1 Claude 自检（启动时设置 YISHU_TEST_CLAUDE=1 才可用）=='
$mine = if (Test-Path $logPath) { Get-Content $logPath -Encoding UTF8 | Where-Object { $_.Contains($marker) } } else { @() }
$hasOk = [bool]($mine | Where-Object { $_ -match 'claude-selftest: Ok' })
$hasStart = [bool]($mine | Where-Object { $_ -match 'claude-selftest: 开始' })
$results['D1 Claude 自检'] = if ($hasOk) { 'PASS' } elseif ($hasStart) { '待完成' } else { 'SKIP' }

Write-Host ''
Write-Host '== 6. 本 PID 日志（末 15 行）=='
$mine | Select-Object -Last 15

Write-Host ''
Write-Host '== 汇总 =='
foreach ($kv in $results.GetEnumerator()) {
  $v = $kv.Value
  if ($v -is [bool]) { $label = if ($v) { 'PASS' } else { 'FAIL' } }
  elseif ($v -eq 'SKIP') { $label = 'SKIP' }
  else { $label = [string]$v }
  "{0,-20} {1}" -f $kv.Key, $label
}
