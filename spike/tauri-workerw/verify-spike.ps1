param(
  [string]$ExePath = "$PSScriptRoot\src-tauri\target\debug\tauri-workerw.exe",
  [string]$PngPath = "$PSScriptRoot\verify-wallpaper.png"
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing

Add-Type @"
using System;
using System.Collections.Generic;
using System.Text;
using System.Runtime.InteropServices;

public class SpikeWin32 {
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

  public const byte VK_LWIN = 0x5B;
  public const byte VK_D = 0x44;

  public static void ShowDesktop() {
    keybd_event(VK_LWIN, 0, 0, UIntPtr.Zero);
    keybd_event(VK_D, 0, 0, UIntPtr.Zero);
    System.Threading.Thread.Sleep(60);
    keybd_event(VK_D, 0, KEYEVENTF_KEYUP, UIntPtr.Zero);
    keybd_event(VK_LWIN, 0, KEYEVENTF_KEYUP, UIntPtr.Zero);
  }
}
"@

function Show-Windows([object[]]$wins) {
  foreach ($w in $wins) {
    "{0,-8} hwnd=0x{1:X8} {2,-36} parent={3}" -f `
      $(if ($w.Visible) { 'visible' } else { 'hidden' }), `
      $w.Hwnd.ToInt64(), `
      $(if ($w.Title) { $w.Title } else { "<无标题 class=$($w.ClassName)>" }), `
      $(if ($w.Parent -ne [IntPtr]::Zero) { $w.ParentClass } else { '<无>' })
  }
}

$logPath = Join-Path $env:TEMP 'yishu-tauri-spike.log'
$results = [ordered]@{}

Write-Host '== 1. 等待 tauri-workerw 进程（取最新启动的）=='
$proc = $null
for ($i = 0; $i -lt 60; $i++) {
  $proc = Get-Process -Name 'tauri-workerw' -ErrorAction SilentlyContinue | Sort-Object StartTime -Descending | Select-Object -First 1
  if ($proc) { break }
  Start-Sleep -Milliseconds 500
}
if (-not $proc) { throw 'tauri-workerw 未启动，请先运行 pnpm tauri dev' }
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
Write-Host '== 2. 窗口列表 =='
$wins = [SpikeWin32]::GetWindowsByPid([uint32]$proc.Id)
Show-Windows $wins

if ($attachLine -and $attachLine.Line -match 'hwnd=0x([0-9a-fA-F]+) workerw=0x([0-9a-fA-F]+)') {
  $childH = [IntPtr][Convert]::ToInt64($Matches[1], 16)
  $wwH = [IntPtr][Convert]::ToInt64($Matches[2], 16)
  $realParent = [SpikeWin32]::GetParent($childH)
  $cls = New-Object System.Text.StringBuilder 128
  [void][SpikeWin32]::GetClassName($realParent, $cls, 128)
  Write-Host ("A1 检查: 壁纸hwnd=0x{0:X} 日志workerw=0x{1:X} 实际父=0x{2:X} 父类={3}" -f $childH.ToInt64(), $wwH.ToInt64(), $realParent.ToInt64(), $cls)
  $results['A1 WorkerW 嵌入'] = ($realParent.ToInt64() -eq $wwH.ToInt64() -and $cls.ToString() -eq 'WorkerW')
} else {
  Write-Host 'A1 检查: 日志中没有本 PID 的 attach 行'
  $results['A1 WorkerW 嵌入'] = $false
}

Write-Host ''
Write-Host '== 3. 截图壁纸区域（先 Win+D 显示桌面，连截两张看动画）=='
[SpikeWin32]::ShowDesktop()
Start-Sleep -Milliseconds 1500
$bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds

function Save-Shot([string]$path) {
  $bmp = New-Object System.Drawing.Bitmap 800, 500
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  # 主屏左上角，包含 HUD（动画帧数）
  $g.CopyFromScreen($bounds.X, $bounds.Y, 0, 0, $bmp.Size)
  $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
  $g.Dispose(); $bmp.Dispose()
}

$shot1 = $PngPath -replace '\.png$', '-1.png'
$shot2 = $PngPath -replace '\.png$', '-2.png'
Save-Shot $shot1
Start-Sleep -Milliseconds 1500
Save-Shot $shot2
Write-Host "截图已保存: $shot1 / $shot2（对比 HUD 帧数与粒子位置）"
[SpikeWin32]::ShowDesktop()
Start-Sleep -Milliseconds 800

Write-Host ''
Write-Host '== 4. 热键 Alt+Shift+Y =='
$cardBefore = $wins | Where-Object { $_.Title -eq 'Yishu Card' } | Select-Object -First 1
$wasVisible = [bool]($cardBefore -and $cardBefore.Visible)
[SpikeWin32]::SendHotkey()
Start-Sleep -Milliseconds 1500
$wins2 = [SpikeWin32]::GetWindowsByPid([uint32]$proc.Id)
Show-Windows $wins2
$cardAfter = $wins2 | Where-Object { $_.Title -eq 'Yishu Card' } | Select-Object -First 1
$results['B1 热键切换卡片'] = [bool]($cardAfter -and ($cardAfter.Visible -ne $wasVisible))

if ($cardAfter -and $cardAfter.Visible) {
  [SpikeWin32]::SendHotkey()
  Start-Sleep -Milliseconds 800
}

Write-Host ''
Write-Host '== 5. 单实例 =='
if (Test-Path $ExePath) {
  $p2 = Start-Process -FilePath $ExePath -PassThru
  Start-Sleep -Seconds 3
  $p2.Refresh()
  $secondExited = $p2.HasExited
  $wins3 = [SpikeWin32]::GetWindowsByPid([uint32]$proc.Id)
  $card3 = $wins3 | Where-Object { $_.Title -eq 'Yishu Card' } | Select-Object -First 1
  $cardVisible = [bool]($card3 -and $card3.Visible)
  Write-Host "第二实例已退出=$secondExited；卡片可见=$cardVisible"
  $results['C1 单实例'] = [bool]($secondExited -and $cardVisible)
} else {
  Write-Host "找不到 exe: $ExePath"
  $results['C1 单实例'] = $false
}

Write-Host ''
Write-Host '== 6. 日志（本 PID）=='
if (Test-Path $logPath) {
  $mine = Get-Content $logPath -Encoding UTF8 | Where-Object { $_.Contains($marker) }
  $mine | Select-Object -Last 40
  $claudeOk = $mine | Where-Object { $_ -match 'claude-selftest: Ok' }
  $results['D1 Claude 调用'] = [bool]$claudeOk
} else {
  Write-Host '（无日志文件）'
  $results['D1 Claude 调用'] = $false
}

Write-Host ''
Write-Host '== 汇总 =='
$results.GetEnumerator() | ForEach-Object { "{0,-18} {1}" -f $_.Key, $(if ($_.Value) { 'PASS' } else { 'FAIL' }) }
