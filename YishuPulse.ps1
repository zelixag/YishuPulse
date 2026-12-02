Add-Type -AssemblyName PresentationFramework, PresentationCore, WindowsBase, System.Windows.Forms, System.Drawing

Add-Type -ReferencedAssemblies System.Windows.Forms @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Windows.Forms;
public static class NativeHelper {
  public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
  [StructLayout(LayoutKind.Sequential)]
  public struct LASTINPUTINFO {
    public uint cbSize;
    public uint dwTime;
  }
  [DllImport("kernel32.dll")] public static extern IntPtr GetConsoleWindow();
  [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
  [DllImport("kernel32.dll")] public static extern ulong GetTickCount64();
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint idAttach, uint idAttachTo, bool fAttach);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern int GetWindowTextLength(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LASTINPUTINFO plii);
  [DllImport("user32.dll")] public static extern IntPtr FindWindow(string lpClassName, string lpWindowName);
  [DllImport("user32.dll")] public static extern IntPtr FindWindowEx(IntPtr hwndParent, IntPtr hwndChildAfter, string lpszClass, string lpszWindow);
  [DllImport("user32.dll")] public static extern IntPtr SendMessageTimeout(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam, uint fuFlags, uint uTimeout, out IntPtr lpdwResult);
  [DllImport("user32.dll")] public static extern IntPtr SetParent(IntPtr hWndChild, IntPtr hWndNewParent);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr hWnd, int X, int Y, int nWidth, int nHeight, bool bRepaint);
  [DllImport("user32.dll", EntryPoint="GetWindowLongPtr")] public static extern IntPtr GetWindowLongPtr(IntPtr hWnd, int nIndex);
  [DllImport("user32.dll", EntryPoint="SetWindowLongPtr")] public static extern IntPtr SetWindowLongPtr(IntPtr hWnd, int nIndex, IntPtr dwNewLong);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern bool SystemParametersInfo(uint uiAction, uint uiParam, string pvParam, uint fWinIni);
  [DllImport("user32.dll", SetLastError=true)] public static extern bool RegisterHotKey(IntPtr hWnd, int id, uint fsModifiers, uint vk);
  [DllImport("user32.dll", SetLastError=true)] public static extern bool UnregisterHotKey(IntPtr hWnd, int id);
  [DllImport("shell32.dll")] public static extern void SHChangeNotify(uint wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2);

  public static void ForceForeground(IntPtr targetHwnd) {
    if (targetHwnd == IntPtr.Zero) return;
    IntPtr fg = GetForegroundWindow();
    uint curThread = GetCurrentThreadId();
    uint pid;
    uint fgThread = fg != IntPtr.Zero ? GetWindowThreadProcessId(fg, out pid) : 0;
    if (fgThread != 0 && fgThread != curThread) {
      AttachThreadInput(fgThread, curThread, true);
      BringWindowToTop(targetHwnd);
      SetForegroundWindow(targetHwnd);
      AttachThreadInput(fgThread, curThread, false);
    } else {
      BringWindowToTop(targetHwnd);
      SetForegroundWindow(targetHwnd);
    }
  }

  public static uint GetIdleSeconds() {
    LASTINPUTINFO lii = new LASTINPUTINFO();
    lii.cbSize = (uint)Marshal.SizeOf(typeof(LASTINPUTINFO));
    if (!GetLastInputInfo(ref lii)) return 0;
    ulong now = GetTickCount64();
    uint tickNow = (uint)(now & 0xFFFFFFFF);
    uint diff = tickNow - lii.dwTime;
    return diff / 1000u;
  }

  public static IntPtr GetWorkerW() {
    IntPtr progman = FindWindow("Progman", null);
    if (progman == IntPtr.Zero) return IntPtr.Zero;
    IntPtr res;
    SendMessageTimeout(progman, 0x052C, IntPtr.Zero, IntPtr.Zero, 0, 1000, out res);
    IntPtr workerw = IntPtr.Zero;
    EnumWindows((hWnd, lParam) => {
      IntPtr defView = FindWindowEx(hWnd, IntPtr.Zero, "SHELLDLL_DefView", null);
      if (defView != IntPtr.Zero) {
        workerw = FindWindowEx(IntPtr.Zero, hWnd, "WorkerW", null);
      }
      return true;
    }, IntPtr.Zero);
    return workerw;
  }

  public static void AttachToWorkerW(IntPtr childHwnd, IntPtr workerW, int width, int height) {
    if (childHwnd == IntPtr.Zero || workerW == IntPtr.Zero) return;
    long style = GetWindowLongPtr(childHwnd, -16).ToInt64();
    style = (style & ~0x80000000L) | 0x40000000L; // clear WS_POPUP, set WS_CHILD
    SetWindowLongPtr(childHwnd, -16, new IntPtr(style));
    long exStyle = GetWindowLongPtr(childHwnd, -20).ToInt64();
    exStyle |= 0x00000080L | 0x08000000L; // WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE
    SetWindowLongPtr(childHwnd, -20, new IntPtr(exStyle));
    SetParent(childHwnd, workerW);
    MoveWindow(childHwnd, 0, 0, width, height, true);
  }

  public static IntPtr FindVisibleWindowByPids(int[] pids) {
    var set = new HashSet<int>(pids);
    IntPtr found = IntPtr.Zero;
    EnumWindows((hWnd, lParam) => {
      if (!IsWindowVisible(hWnd) || GetWindowTextLength(hWnd) <= 0) return true;
      uint pid;
      GetWindowThreadProcessId(hWnd, out pid);
      if (set.Contains((int)pid)) {
        found = hWnd;
        return false;
      }
      return true;
    }, IntPtr.Zero);
    return found;
  }
}

public class HotKeyListener : NativeWindow, IDisposable {
  public event Action<int> HotKeyPressed;
  public HotKeyListener() {
    CreateHandle(new CreateParams());
  }
  public bool Register(int id, uint mod, uint vk) {
    return NativeHelper.RegisterHotKey(this.Handle, id, mod, vk);
  }
  protected override void WndProc(ref Message m) {
    if (m.Msg == 0x0312) {
      var handler = HotKeyPressed;
      if (handler != null) handler(m.WParam.ToInt32());
    }
    base.WndProc(ref m);
  }
  public void Dispose() {
    if (this.Handle != IntPtr.Zero) {
      NativeHelper.UnregisterHotKey(this.Handle, 9001);
      NativeHelper.UnregisterHotKey(this.Handle, 9002);
      DestroyHandle();
    }
  }
}

public static class ClaudeRunner {
  private static readonly object _lock = new object();
  private static bool _busy = false;
  private static bool _done = false;
  private static int _exitCode = 0;
  private static string _stdout = "";
  private static string _stderr = "";
  private static string _question = "";
  private static System.Diagnostics.Process _proc = null;

  public static bool IsBusy { get { lock (_lock) { return _busy; } } }
  public static bool HasResult { get { lock (_lock) { return _done; } } }

  public static bool StartAsync(string exePath, string arguments, string workDir, string question) {
    lock (_lock) {
      if (_busy) return false;
      _busy = true;
      _done = false;
      _exitCode = 0;
      _stdout = "";
      _stderr = "";
      _question = question;
    }
    var th = new System.Threading.Thread(() => {
      int code = -1;
      string so = "", se = "";
      try {
        var psi = new System.Diagnostics.ProcessStartInfo();
        psi.FileName = exePath;
        psi.Arguments = arguments;
        psi.WorkingDirectory = workDir;
        psi.UseShellExecute = false;
        psi.RedirectStandardInput = true;
        psi.RedirectStandardOutput = true;
        psi.RedirectStandardError = true;
        psi.StandardOutputEncoding = new System.Text.UTF8Encoding(false);
        psi.StandardErrorEncoding = new System.Text.UTF8Encoding(false);
        psi.CreateNoWindow = true;
        using (var p = System.Diagnostics.Process.Start(psi)) {
          lock (_lock) { _proc = p; }
          try {
            var stdin = new System.IO.StreamWriter(p.StandardInput.BaseStream, new System.Text.UTF8Encoding(false));
            stdin.Write(question ?? "");
            stdin.Flush();
            stdin.Close();
          } catch { try { p.StandardInput.Close(); } catch {} }
          so = p.StandardOutput.ReadToEnd();
          se = p.StandardError.ReadToEnd();
          p.WaitForExit();
          code = p.ExitCode;
        }
      } catch (Exception ex) {
        se = ex.Message;
      }
      lock (_lock) {
        _proc = null;
        _exitCode = code;
        _stdout = so ?? "";
        _stderr = se ?? "";
        _busy = false;
        _done = true;
      }
    });
    th.IsBackground = true;
    th.Start();
    return true;
  }

  public static string[] ConsumeResult() {
    lock (_lock) {
      if (!_done) return null;
      _done = false;
      return new string[] { _exitCode.ToString(), _stdout, _stderr, _question };
    }
  }

  public static void Cancel() {
    lock (_lock) {
      try { if (_proc != null && !_proc.HasExited) _proc.Kill(); } catch {}
    }
  }
}
"@
$consoleHwnd = [NativeHelper]::GetConsoleWindow()
if ($consoleHwnd -ne [IntPtr]::Zero) { [void][NativeHelper]::ShowWindow($consoleHwnd, 0) }

$createdNew = $false
$mutex = New-Object System.Threading.Mutex($false, 'Local\YishuPulseDesktopWidget', [ref]$createdNew)
if (-not $createdNew) { exit 0 }

$rootDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$metabolizeScript = Join-Path $rootDir 'metabolize.ps1'
$logFile = Join-Path $rootDir 'logs\metabolize.log'
. (Join-Path $rootDir 'semantic-launcher.ps1')
Initialize-SemanticCatalog

$origWallpaper = ''
try {
  $origWallpaper = (Get-ItemProperty 'HKCU:\Control Panel\Desktop' -ErrorAction SilentlyContinue).WallPaper
} catch {}

$app = New-Object System.Windows.Application
$app.ShutdownMode = [System.Windows.ShutdownMode]::OnExplicitShutdown

# ==============================================================================
# 1. LIVE BREATHING WALLPAPER WINDOW (Attached behind desktop icons in WorkerW)
# ==============================================================================
$virt = [System.Windows.Forms.SystemInformation]::VirtualScreen
$screens = [System.Windows.Forms.Screen]::AllScreens

$wallWin = New-Object System.Windows.Window
$wallWin.Title = 'YishuPulseWallpaper'
$wallWin.WindowStyle = [System.Windows.WindowStyle]::None
$wallWin.ResizeMode = [System.Windows.ResizeMode]::NoResize
$wallWin.AllowsTransparency = $false
$wallWin.ShowInTaskbar = $false
$wallWin.ShowActivated = $false
$wallWin.Background = [System.Windows.Media.Brushes]::Black
$wallWin.Left = $virt.Left
$wallWin.Top = $virt.Top
$wallWin.Width = $virt.Width
$wallWin.Height = $virt.Height

$wallRoot = New-Object System.Windows.Controls.Canvas
$wallRoot.Width = $virt.Width
$wallRoot.Height = $virt.Height
$wallRoot.Background = New-Object System.Windows.Media.SolidColorBrush([System.Windows.Media.Color]::FromRgb(4, 10, 22))
$wallWin.Content = $wallRoot

$script:wallpaperEnabled = $true
$script:classicBlendMode = $true
$script:workerW = [IntPtr]::Zero
$script:wallOverlays = @()
$script:wallAuras = @()
$script:wallAuraStops = @()
$script:wallRings = @()
$script:wallWave = $null
$script:wallWaveContainerWidth = 680.0
$script:wallStatusText = $null
$script:wallSubText = $null
$script:wallMotes = @()
$script:wallAlien = $null

$primaryScreen = $screens | Where-Object { $_.Primary } | Select-Object -First 1
if (-not $primaryScreen) { $primaryScreen = $screens[0] }

foreach ($scr in $screens) {
  $ox = $scr.Bounds.Left - $virt.Left
  $oy = $scr.Bounds.Top - $virt.Top
  $sw = [double]$scr.Bounds.Width
  $sh = [double]$scr.Bounds.Height

  $panel = New-Object System.Windows.Controls.Grid
  $panel.Width = $sw
  $panel.Height = $sh
  $panel.ClipToBounds = $true
  [System.Windows.Controls.Canvas]::SetLeft($panel, $ox)
  [System.Windows.Controls.Canvas]::SetTop($panel, $oy)

  # Optional soft blend of existing Windows hero wallpaper for familiar blue depth
  if ($origWallpaper -and (Test-Path $origWallpaper)) {
    try {
      $bmpImg = New-Object System.Windows.Media.Imaging.BitmapImage
      $bmpImg.BeginInit()
      $bmpImg.UriSource = New-Object System.Uri($origWallpaper)
      $bmpImg.CacheOption = [System.Windows.Media.Imaging.BitmapCacheOption]::OnLoad
      $bmpImg.EndInit()
      $bgImg = New-Object System.Windows.Controls.Image
      $bgImg.Source = $bmpImg
      $bgImg.Stretch = [System.Windows.Media.Stretch]::UniformToFill
      $bgImg.Opacity = 0.36
      $panel.Children.Add($bgImg) | Out-Null
      $script:wallOverlays += $bgImg
    } catch {}
  }

  # Dark vignette so desktop icon captions always stay crisp
  $vig = New-Object System.Windows.Shapes.Rectangle
  $vigGrad = New-Object System.Windows.Media.RadialGradientBrush
  $vigGrad.Center = [System.Windows.Point]::new(0.5, 0.48)
  $vigGrad.GradientOrigin = [System.Windows.Point]::new(0.5, 0.48)
  $vigGrad.RadiusX = 0.72
  $vigGrad.RadiusY = 0.72
  $vigGrad.GradientStops.Add((New-Object System.Windows.Media.GradientStop([System.Windows.Media.Color]::FromArgb(30, 4, 10, 22), 0.0)))
  $vigGrad.GradientStops.Add((New-Object System.Windows.Media.GradientStop([System.Windows.Media.Color]::FromArgb(165, 3, 7, 16), 1.0)))
  $vig.Fill = $vigGrad
  $panel.Children.Add($vig) | Out-Null

  # Central Breathing Aurora
  $auraSize = if ($scr.Primary) { 920.0 } else { 720.0 }
  $aura = New-Object System.Windows.Shapes.Ellipse
  $aura.Width = $auraSize
  $aura.Height = $auraSize
  $aura.HorizontalAlignment = 'Center'
  $aura.VerticalAlignment = 'Center'
  $aura.RenderTransformOrigin = [System.Windows.Point]::new(0.5, 0.5)
  $auraScale = New-Object System.Windows.Media.ScaleTransform(1.0, 1.0)
  $aura.RenderTransform = $auraScale

  $auraBrush = New-Object System.Windows.Media.RadialGradientBrush
  $stop0 = New-Object System.Windows.Media.GradientStop([System.Windows.Media.Color]::FromArgb(135, 56, 189, 248), 0.0)
  $stop1 = New-Object System.Windows.Media.GradientStop([System.Windows.Media.Color]::FromArgb(52, 56, 189, 248), 0.48)
  $stop2 = New-Object System.Windows.Media.GradientStop([System.Windows.Media.Color]::FromArgb(0, 4, 10, 22), 1.0)
  $auraBrush.GradientStops.Add($stop0)
  $auraBrush.GradientStops.Add($stop1)
  $auraBrush.GradientStops.Add($stop2)
  $aura.Fill = $auraBrush
  $panel.Children.Add($aura) | Out-Null
  $script:wallAuras += @{ Shape = $aura; Scale = $auraScale; Primary = $scr.Primary }
  $script:wallAuraStops += @{ S0 = $stop0; S1 = $stop1 }

  if ($scr.Primary) {
    # Three concentric slow breathing light rings on primary display
    $ringSpecs = @(
      @{ Size = 320.0; Offset = 0.00; BaseAlpha = 76; Thick = 1.4 },
      @{ Size = 500.0; Offset = 0.22; BaseAlpha = 52; Thick = 1.1 },
      @{ Size = 700.0; Offset = 0.45; BaseAlpha = 34; Thick = 0.9 }
    )
    foreach ($rs in $ringSpecs) {
      $ring = New-Object System.Windows.Shapes.Ellipse
      $ring.Width = $rs.Size
      $ring.Height = $rs.Size
      $ring.HorizontalAlignment = 'Center'
      $ring.VerticalAlignment = 'Center'
      $ring.StrokeThickness = $rs.Thick
      $ringBrush = New-Object System.Windows.Media.SolidColorBrush([System.Windows.Media.Color]::FromArgb([byte]$rs.BaseAlpha, 56, 189, 248))
      $ring.Stroke = $ringBrush
      $ring.RenderTransformOrigin = [System.Windows.Point]::new(0.5, 0.5)
      $rScale = New-Object System.Windows.Media.ScaleTransform(1.0, 1.0)
      $ring.RenderTransform = $rScale
      $panel.Children.Add($ring) | Out-Null
      $script:wallRings += @{ Shape = $ring; Brush = $ringBrush; Scale = $rScale; Offset = $rs.Offset; BaseAlpha = $rs.BaseAlpha }
    }

    # Giant companion alien face floating inside the breathing rings
    $alienCanvas = New-Object System.Windows.Controls.Canvas
    $alienCanvas.Width = 300
    $alienCanvas.Height = 320
    $alienCanvas.HorizontalAlignment = 'Center'
    $alienCanvas.VerticalAlignment = 'Center'
    $alienCanvas.RenderTransformOrigin = [System.Windows.Point]::new(0.5, 0.5)
    $alienScale = New-Object System.Windows.Media.ScaleTransform(1.0, 1.0)
    $alienCanvas.RenderTransform = $alienScale

    $alienHead = New-Object System.Windows.Shapes.Ellipse
    $alienHead.Width = 240
    $alienHead.Height = 270
    $alienHeadBrush = New-Object System.Windows.Media.RadialGradientBrush
    $alienHeadBrush.Center = [System.Windows.Point]::new(0.38, 0.30)
    $alienHeadBrush.GradientOrigin = [System.Windows.Point]::new(0.35, 0.26)
    $alienHeadBrush.RadiusX = 0.75
    $alienHeadBrush.RadiusY = 0.80
    $alienHeadBrush.GradientStops.Add((New-Object System.Windows.Media.GradientStop([System.Windows.Media.Color]::FromArgb(255, 125, 211, 252), 0.0)))
    $alienHeadBrush.GradientStops.Add((New-Object System.Windows.Media.GradientStop([System.Windows.Media.Color]::FromArgb(255, 56, 189, 248), 0.35)))
    $alienHeadBrush.GradientStops.Add((New-Object System.Windows.Media.GradientStop([System.Windows.Media.Color]::FromArgb(255, 11, 74, 111), 0.78)))
    $alienHeadBrush.GradientStops.Add((New-Object System.Windows.Media.GradientStop([System.Windows.Media.Color]::FromArgb(255, 6, 32, 51), 1.0)))
    $alienHead.Fill = $alienHeadBrush
    [System.Windows.Controls.Canvas]::SetLeft($alienHead, 30)
    [System.Windows.Controls.Canvas]::SetTop($alienHead, 25)
    $alienCanvas.Children.Add($alienHead) | Out-Null

    foreach ($es in @(@{ Left = 71.0; Top = 92.0; Angle = -8 }, @{ Left = 161.0; Top = 92.0; Angle = 8 })) {
      $eye = New-Object System.Windows.Shapes.Ellipse
      $eye.Width = 68
      $eye.Height = 88
      $eye.Fill = New-Object System.Windows.Media.SolidColorBrush([System.Windows.Media.Color]::FromRgb(6, 18, 28))
      $eye.RenderTransformOrigin = [System.Windows.Point]::new(0.5, 0.5)
      $eye.RenderTransform = New-Object System.Windows.Media.RotateTransform($es.Angle)
      [System.Windows.Controls.Canvas]::SetLeft($eye, $es.Left)
      [System.Windows.Controls.Canvas]::SetTop($eye, $es.Top)
      $alienCanvas.Children.Add($eye) | Out-Null

      $glint = New-Object System.Windows.Shapes.Ellipse
      $glint.Width = 16
      $glint.Height = 18
      $glint.Fill = New-Object System.Windows.Media.SolidColorBrush([System.Windows.Media.Color]::FromArgb(230, 207, 243, 255))
      [System.Windows.Controls.Canvas]::SetLeft($glint, $es.Left + 15)
      [System.Windows.Controls.Canvas]::SetTop($glint, $es.Top + 14)
      $alienCanvas.Children.Add($glint) | Out-Null
    }

    $alienMouth = New-Object System.Windows.Shapes.Ellipse
    $alienMouth.Width = 64
    $alienMouth.Height = 16
    $alienMouth.Fill = New-Object System.Windows.Media.SolidColorBrush([System.Windows.Media.Color]::FromArgb(235, 125, 211, 252))
    $alienMouth.RenderTransformOrigin = [System.Windows.Point]::new(0.5, 0.5)
    $alienMouthScale = New-Object System.Windows.Media.ScaleTransform(1.0, 1.0)
    $alienMouth.RenderTransform = $alienMouthScale
    [System.Windows.Controls.Canvas]::SetLeft($alienMouth, 118)
    [System.Windows.Controls.Canvas]::SetTop($alienMouth, 238)
    $alienCanvas.Children.Add($alienMouth) | Out-Null

    $panel.Children.Add($alienCanvas) | Out-Null
    $script:wallAlien = @{ Scale = $alienScale; MouthScale = $alienMouthScale; Mouth = $alienMouth }

    # Floating bioluminescent motes canvas
    $moteCanvas = New-Object System.Windows.Controls.Canvas
    $moteCanvas.Width = $sw
    $moteCanvas.Height = $sh
    $rng = New-Object System.Random(202612)
    for ($m = 0; $m -lt 18; $m++) {
      $sz = $rng.Next(3, 8)
      $mote = New-Object System.Windows.Shapes.Ellipse
      $mote.Width = $sz
      $mote.Height = $sz
      $mBrush = New-Object System.Windows.Media.SolidColorBrush([System.Windows.Media.Color]::FromArgb(140, 125, 211, 252))
      $mote.Fill = $mBrush
      $bx = $sw * (0.16 + 0.68 * $rng.NextDouble())
      $by = $sh * (0.18 + 0.66 * $rng.NextDouble())
      [System.Windows.Controls.Canvas]::SetLeft($mote, $bx)
      [System.Windows.Controls.Canvas]::SetTop($mote, $by)
      $moteCanvas.Children.Add($mote) | Out-Null
      $script:wallMotes += @{
        Shape = $mote; Brush = $mBrush; BaseX = $bx; BaseY = $by
        SpeedY = 0.14 + 0.22 * $rng.NextDouble()
        Phase = $rng.NextDouble() * 6.283
        BaseOpacity = 0.20 + 0.45 * $rng.NextDouble()
        MaxH = $sh
      }
    }
    $panel.Children.Add($moteCanvas) | Out-Null

    # Bottom-center ambient horizon wave + vital sign caption (cleanly above taskbar, away from side icons)
    $footer = New-Object System.Windows.Controls.StackPanel
    $footer.HorizontalAlignment = 'Center'
    $footer.VerticalAlignment = 'Bottom'
    $footer.Margin = New-Object System.Windows.Thickness(0, 0, 0, 56)

    $wallWaveCanvas = New-Object System.Windows.Controls.Canvas
    $wallWaveCanvas.Width = $script:wallWaveContainerWidth
    $wallWaveCanvas.Height = 32
    $wallWaveCanvas.HorizontalAlignment = 'Center'
    $wallWaveCanvas.Margin = New-Object System.Windows.Thickness(0, 0, 0, 6)
    $script:wallWave = New-Object System.Windows.Shapes.Polyline
    $script:wallWave.StrokeThickness = 1.4
    $script:wallWave.StrokeLineJoin = [System.Windows.Media.PenLineJoin]::Round
    $script:wallWave.Opacity = 0.65
    $script:wallWave.Stroke = New-Object System.Windows.Media.SolidColorBrush([System.Windows.Media.Color]::FromRgb(125, 211, 252))
    $wallWaveCanvas.Children.Add($script:wallWave) | Out-Null
    $footer.Children.Add($wallWaveCanvas) | Out-Null

    $statusPill = New-Object System.Windows.Controls.Border
    $statusPill.CornerRadius = New-Object System.Windows.CornerRadius(14)
    $statusPill.Padding = New-Object System.Windows.Thickness(14, 5, 14, 5)
    $statusPill.HorizontalAlignment = 'Center'
    $statusPill.Background = New-Object System.Windows.Media.SolidColorBrush([System.Windows.Media.Color]::FromArgb(72, 8, 15, 30))

    $statusStack = New-Object System.Windows.Controls.StackPanel
    $statusStack.Orientation = 'Horizontal'
    $statusStack.HorizontalAlignment = 'Center'

    $script:wallStatusText = New-Object System.Windows.Controls.TextBlock
    $script:wallStatusText.Text = 'YishuPulse · 平静吐息'
    $script:wallStatusText.FontFamily = New-Object System.Windows.Media.FontFamily('Microsoft YaHei UI')
    $script:wallStatusText.FontSize = 12
    $script:wallStatusText.FontWeight = [System.Windows.FontWeights]::SemiBold
    $script:wallStatusText.Foreground = New-Object System.Windows.Media.SolidColorBrush([System.Windows.Media.Color]::FromArgb(225, 226, 232, 240))
    $statusStack.Children.Add($script:wallStatusText) | Out-Null

    $script:wallSubText = New-Object System.Windows.Controls.TextBlock
    $script:wallSubText.Text = '   ·   Alt+Y 随时唤起 · 说句话打开应用或找奕舒'
    $script:wallSubText.FontFamily = New-Object System.Windows.Media.FontFamily('Microsoft YaHei UI')
    $script:wallSubText.FontSize = 11.5
    $script:wallSubText.Foreground = New-Object System.Windows.Media.SolidColorBrush([System.Windows.Media.Color]::FromArgb(180, 148, 163, 184))
    $statusStack.Children.Add($script:wallSubText) | Out-Null

    $statusPill.Child = $statusStack
    $footer.Children.Add($statusPill) | Out-Null
    $panel.Children.Add($footer) | Out-Null
  }

  $wallRoot.Children.Add($panel) | Out-Null
}

$wallWin.Add_SourceInitialized({
  $hwnd = (New-Object System.Windows.Interop.WindowInteropHelper($wallWin)).Handle
  $script:workerW = [NativeHelper]::GetWorkerW()
  if ($script:workerW -ne [IntPtr]::Zero) {
    [NativeHelper]::AttachToWorkerW($hwnd, $script:workerW, $virt.Width, $virt.Height)
  }
})

# ==============================================================================
# 2. COMPANION INTERACTION CARD WINDOW (On-demand / Non-intrusive)
# ==============================================================================
[xml]$xaml = @'
<Window xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
        xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
        Title="YishuPulse"
        Width="376" Height="242"
        WindowStyle="None"
        AllowsTransparency="True"
        Background="Transparent"
        ShowInTaskbar="False"
        ResizeMode="NoResize"
        Topmost="False">
  <Border x:Name="CardBorder" Margin="8" CornerRadius="16" Background="#EA0B1220" BorderBrush="#4438BDF8" BorderThickness="1">
    <Border.Effect>
      <DropShadowEffect x:Name="CardShadow" Color="#000000" BlurRadius="18" ShadowDepth="2" Opacity="0.5" />
    </Border.Effect>
    <Grid ClipToBounds="True">
      <Border x:Name="CardAura" CornerRadius="15" Opacity="0.25" IsHitTestVisible="False">
        <Border.Background>
          <RadialGradientBrush Center="0.12,0.16" GradientOrigin="0.12,0.16" RadiusX="0.72" RadiusY="0.75">
            <GradientStop x:Name="AuraStop0" Color="#5538BDF8" Offset="0.0" />
            <GradientStop x:Name="AuraStop1" Color="#1438BDF8" Offset="0.55" />
            <GradientStop Color="#000B1220" Offset="1.0" />
          </RadialGradientBrush>
        </Border.Background>
      </Border>

      <Grid x:Name="RootGrid" Margin="14,11,14,11">
        <Grid.RowDefinitions>
          <RowDefinition Height="Auto" />
          <RowDefinition Height="Auto" />
          <RowDefinition Height="Auto" />
          <RowDefinition Height="Auto" />
          <RowDefinition Height="Auto" />
          <RowDefinition Height="Auto" />
          <RowDefinition Height="Auto" />
        </Grid.RowDefinitions>

        <Grid Grid.Row="0" Margin="0,0,0,9">
          <Grid.ColumnDefinitions>
            <ColumnDefinition Width="Auto" />
            <ColumnDefinition Width="*" />
            <ColumnDefinition Width="Auto" />
          </Grid.ColumnDefinitions>

          <Grid x:Name="OrbHitArea" Grid.Column="0" Width="42" Height="42" Margin="0,0,10,0" Cursor="Hand"
                ToolTip="单击：陪你深呼吸一次 · 双击：切换灵珠/卡片">
            <Ellipse x:Name="RippleRing" Width="38" Height="38" Stroke="#38BDF8" StrokeThickness="1.2" Opacity="0" RenderTransformOrigin="0.5,0.5">
              <Ellipse.RenderTransform>
                <ScaleTransform x:Name="RippleScale" ScaleX="1" ScaleY="1" />
              </Ellipse.RenderTransform>
            </Ellipse>
            <Ellipse x:Name="HaloOrb" Width="38" Height="38" Fill="#4438BDF8" RenderTransformOrigin="0.5,0.5">
              <Ellipse.RenderTransform>
                <ScaleTransform x:Name="HaloScale" ScaleX="1" ScaleY="1" />
              </Ellipse.RenderTransform>
            </Ellipse>
            <Grid x:Name="AlienFace" Width="38" Height="38" RenderTransformOrigin="0.5,0.5" IsHitTestVisible="False">
              <Grid.RenderTransform>
                <ScaleTransform x:Name="OrbScale" ScaleX="1" ScaleY="1" />
              </Grid.RenderTransform>
              <Canvas Width="38" Height="38">
                <Ellipse x:Name="AlienHead" Canvas.Left="1" Canvas.Top="0" Width="36" Height="38">
                  <Ellipse.Fill>
                    <RadialGradientBrush Center="0.38,0.30" GradientOrigin="0.35,0.26" RadiusX="0.75" RadiusY="0.80">
                      <GradientStop Color="#7DD3FC" Offset="0.0" />
                      <GradientStop Color="#38BDF8" Offset="0.35" />
                      <GradientStop Color="#0B4A6F" Offset="0.78" />
                      <GradientStop Color="#062033" Offset="1.0" />
                    </RadialGradientBrush>
                  </Ellipse.Fill>
                </Ellipse>
                <Ellipse Canvas.Left="7.5" Canvas.Top="11.5" Width="10.5" Height="13.5" Fill="#06121C" RenderTransformOrigin="0.5,0.5">
                  <Ellipse.RenderTransform>
                    <RotateTransform Angle="-10" />
                  </Ellipse.RenderTransform>
                </Ellipse>
                <Ellipse Canvas.Left="19.5" Canvas.Top="11.5" Width="10.5" Height="13.5" Fill="#06121C" RenderTransformOrigin="0.5,0.5">
                  <Ellipse.RenderTransform>
                    <RotateTransform Angle="10" />
                  </Ellipse.RenderTransform>
                </Ellipse>
                <Ellipse Canvas.Left="10.5" Canvas.Top="14.5" Width="2.6" Height="3" Fill="#CFF3FF" Opacity="0.95" />
                <Ellipse Canvas.Left="22.5" Canvas.Top="14.5" Width="2.6" Height="3" Fill="#CFF3FF" Opacity="0.95" />
                <Ellipse x:Name="AlienMouth" Canvas.Left="14.5" Canvas.Top="28.5" Width="9" Height="2.6" Fill="#7DD3FC" RenderTransformOrigin="0.5,0.5">
                  <Ellipse.RenderTransform>
                    <ScaleTransform x:Name="MouthScale" ScaleX="1" ScaleY="1" />
                  </Ellipse.RenderTransform>
                </Ellipse>
              </Canvas>
            </Grid>
          </Grid>

          <StackPanel Grid.Column="1" VerticalAlignment="Center">
            <StackPanel Orientation="Horizontal" VerticalAlignment="Center">
              <TextBlock x:Name="TitleText" Text="YishuPulse" FontFamily="Segoe UI, Microsoft YaHei UI" FontSize="12.5" FontWeight="SemiBold" Foreground="#F1F5F9" />
              <Border x:Name="StateBadge" Margin="6,0,0,0" Padding="6,1.5" CornerRadius="8" Background="#2238BDF8">
                <TextBlock x:Name="StateText" Text="平静吐息" FontFamily="Microsoft YaHei UI" FontSize="10" Foreground="#7DD3FC" />
              </Border>
            </StackPanel>
          </StackPanel>

          <StackPanel Grid.Column="2" Orientation="Horizontal" VerticalAlignment="Center">
            <Canvas x:Name="WaveCanvas" Width="46" Height="20" Margin="0,0,6,0" ClipToBounds="True">
              <Polyline x:Name="BreathWave" Stroke="#38BDF8" StrokeThickness="1.5" StrokeLineJoin="Round" Opacity="0.92" Points="0,10 46,10" />
            </Canvas>
            <Button x:Name="ModeBtn" Content="灵珠" ToolTip="切换迷你呼吸灵珠 / 完整卡片" Padding="5,2" Margin="0,0,3,0"
                    Background="#14FFFFFF" Foreground="#CBD5E1" BorderThickness="0" FontFamily="Microsoft YaHei UI" FontSize="10" Cursor="Hand" />
            <Button x:Name="PinBtn" Content="置顶" ToolTip="切换置顶显示" Padding="5,2" Margin="0,0,3,0"
                    Background="#14FFFFFF" Foreground="#94A3B8" BorderThickness="0" FontFamily="Microsoft YaHei UI" FontSize="10" Cursor="Hand" />
            <Button x:Name="HideBtn" Content="—" ToolTip="收起至托盘（桌面背景仍会持续呼吸）" Padding="5,2"
                    Background="#14FFFFFF" Foreground="#94A3B8" BorderThickness="0" FontFamily="Segoe UI" FontSize="10" Cursor="Hand" />
          </StackPanel>
        </Grid>

        <Grid x:Name="MetricsRow" Grid.Row="1" Margin="0,0,0,9">
          <Grid.ColumnDefinitions>
            <ColumnDefinition Width="*" />
            <ColumnDefinition Width="6" />
            <ColumnDefinition Width="*" />
            <ColumnDefinition Width="6" />
            <ColumnDefinition Width="*" />
          </Grid.ColumnDefinitions>

          <Border Grid.Column="0" Background="#12FFFFFF" CornerRadius="9" Padding="8,6">
            <StackPanel>
              <TextBlock Text="CPU 脉搏" FontFamily="Microsoft YaHei UI" FontSize="9.5" Foreground="#94A3B8" />
              <TextBlock x:Name="CpuText" Text="--%" FontFamily="Segoe UI" FontSize="13.5" FontWeight="SemiBold" Foreground="#E2E8F0" />
            </StackPanel>
          </Border>
          <Border Grid.Column="2" Background="#12FFFFFF" CornerRadius="9" Padding="8,6">
            <StackPanel>
              <TextBlock Text="内存呼吸" FontFamily="Microsoft YaHei UI" FontSize="9.5" Foreground="#94A3B8" />
              <TextBlock x:Name="RamText" Text="--%" FontFamily="Segoe UI" FontSize="13.5" FontWeight="SemiBold" Foreground="#E2E8F0" />
            </StackPanel>
          </Border>
          <Border Grid.Column="4" Background="#12FFFFFF" CornerRadius="9" Padding="8,6">
            <StackPanel>
              <TextBlock Text="C盘余量" FontFamily="Microsoft YaHei UI" FontSize="9.5" Foreground="#94A3B8" />
              <TextBlock x:Name="DiskText" Text="--G" FontFamily="Segoe UI" FontSize="13.5" FontWeight="SemiBold" Foreground="#E2E8F0" />
            </StackPanel>
          </Border>
        </Grid>

        <TextBlock x:Name="DigestText" Grid.Row="2" Margin="2,0,2,9"
                   Text="桌面背景已在底层同步吐息…"
                   FontFamily="Microsoft YaHei UI" FontSize="10.5" Foreground="#CBD5E1" TextTrimming="CharacterEllipsis" />

        <Grid x:Name="ActionRow" Grid.Row="3" Margin="0,0,0,8">
          <Grid.ColumnDefinitions>
            <ColumnDefinition Width="*" />
            <ColumnDefinition Width="6" />
            <ColumnDefinition Width="*" />
            <ColumnDefinition Width="6" />
            <ColumnDefinition Width="*" />
          </Grid.ColumnDefinitions>
          <Button x:Name="CleanBtn" Grid.Column="0" Content="立即代谢" Padding="0,5"
                  Background="#2638BDF8" Foreground="#E0F2FE" BorderBrush="#4438BDF8" BorderThickness="1"
                  FontFamily="Microsoft YaHei UI" FontSize="11" FontWeight="SemiBold" Cursor="Hand" />
          <Button x:Name="ArchiveBtn" Grid.Column="2" Content="下载归档" Padding="0,5"
                  Background="#14FFFFFF" Foreground="#CBD5E1" BorderBrush="#26FFFFFF" BorderThickness="1"
                  FontFamily="Microsoft YaHei UI" FontSize="11" Cursor="Hand" />
          <Button x:Name="LogBtn" Grid.Column="4" Content="早报日志" Padding="0,5"
                  Background="#14FFFFFF" Foreground="#CBD5E1" BorderBrush="#26FFFFFF" BorderThickness="1"
                  FontFamily="Microsoft YaHei UI" FontSize="11" Cursor="Hand" />
        </Grid>

        <!-- Row 4: Direct Claude CLI Reply Panel -->
        <Border x:Name="ReplyBorder" Grid.Row="4" Visibility="Collapsed" Margin="0,0,0,8"
                CornerRadius="9" Background="#160F172A" BorderBrush="#3338BDF8" BorderThickness="1" Padding="9,7">
          <Grid>
            <Grid.RowDefinitions>
              <RowDefinition Height="Auto" />
              <RowDefinition Height="Auto" />
            </Grid.RowDefinitions>
            <Grid Grid.Row="0" Margin="0,0,0,4">
              <TextBlock Text="奕舒 · Claude" FontFamily="Microsoft YaHei UI" FontSize="9.5" FontWeight="SemiBold" Foreground="#7DD3FC" VerticalAlignment="Center" />
              <StackPanel Orientation="Horizontal" HorizontalAlignment="Right">
                <Button x:Name="CopyReplyBtn" Content="复制" Padding="5,1" Margin="0,0,4,0"
                        Background="#14FFFFFF" Foreground="#94A3B8" BorderThickness="0" FontFamily="Microsoft YaHei UI" FontSize="9.5" Cursor="Hand" />
                <Button x:Name="CloseReplyBtn" Content="×" Padding="5,0"
                        Background="#14FFFFFF" Foreground="#94A3B8" BorderThickness="0" FontFamily="Segoe UI" FontSize="10" Cursor="Hand" />
              </StackPanel>
            </Grid>
            <ScrollViewer Grid.Row="1" MaxHeight="88" VerticalScrollBarVisibility="Auto">
              <TextBox x:Name="ReplyText" IsReadOnly="True" TextWrapping="Wrap" Background="Transparent" BorderThickness="0"
                       Foreground="#E2E8F0" FontFamily="Microsoft YaHei UI" FontSize="11.5" Padding="0" />
            </ScrollViewer>
          </Grid>
        </Border>

        <!-- Row 5: Semantic App Candidate Pills -->
        <WrapPanel x:Name="SuggestPanel" Grid.Row="5" Margin="0,0,0,7" Visibility="Collapsed" />

        <!-- Row 6: Natural-language Launch / Direct Claude CLI -->
        <Grid x:Name="ChatRow" Grid.Row="6">
          <Grid.ColumnDefinitions>
            <ColumnDefinition Width="*" />
            <ColumnDefinition Width="6" />
            <ColumnDefinition Width="Auto" />
            <ColumnDefinition Width="5" />
            <ColumnDefinition Width="Auto" />
          </Grid.ColumnDefinitions>
          <Border Grid.Column="0" CornerRadius="7" Background="#14FFFFFF" BorderBrush="#2E94A3B8" BorderThickness="1" Padding="8,4">
            <Grid>
              <TextBlock x:Name="ChatPlaceholder" Text="说句话打开应用，或直接问奕舒… (Esc收起)" Foreground="#64748B"
                         FontFamily="Microsoft YaHei UI" FontSize="11" VerticalAlignment="Center" IsHitTestVisible="False" />
              <TextBox x:Name="ChatBox" Background="Transparent" BorderThickness="0" Foreground="#F8FAFC" CaretBrush="#38BDF8"
                       FontFamily="Microsoft YaHei UI" FontSize="11" VerticalContentAlignment="Center" Padding="0" />
            </Grid>
          </Border>
          <Button x:Name="RunBtn" Grid.Column="2" Content="打开" Visibility="Collapsed" ToolTip="按回车打开最匹配的应用" Padding="9,5"
                  Background="#2E34D399" Foreground="#D1FAE5" BorderBrush="#5534D399" BorderThickness="1"
                  FontFamily="Microsoft YaHei UI" FontSize="11" FontWeight="SemiBold" Cursor="Hand" />
          <Button x:Name="AskBtn" Grid.Column="4" Content="问奕舒" ToolTip="直接调用 Claude CLI 对话回答（无需粘贴）" Padding="10,5"
                  Background="#2E38BDF8" Foreground="#E0F2FE" BorderBrush="#5538BDF8" BorderThickness="1"
                  FontFamily="Microsoft YaHei UI" FontSize="11" FontWeight="SemiBold" Cursor="Hand" />
        </Grid>
      </Grid>
    </Grid>
  </Border>
</Window>
'@

$reader = New-Object System.Xml.XmlNodeReader $xaml
$win = [System.Windows.Markup.XamlReader]::Load($reader)

$work = [System.Windows.Forms.SystemInformation]::WorkingArea
$win.Left = $work.Right - $win.Width - 12
$win.Top = $work.Bottom - $win.Height - 12

$CardBorder  = $win.FindName('CardBorder')
$CardAura    = $win.FindName('CardAura')
$AuraStop0   = $win.FindName('AuraStop0')
$AuraStop1   = $win.FindName('AuraStop1')
$RootGrid    = $win.FindName('RootGrid')
$OrbHitArea  = $win.FindName('OrbHitArea')
$RippleRing  = $win.FindName('RippleRing')
$RippleScale = $win.FindName('RippleScale')
$HaloOrb     = $win.FindName('HaloOrb')
$AlienFace   = $win.FindName('AlienFace')
$AlienHead   = $win.FindName('AlienHead')
$AlienMouth  = $win.FindName('AlienMouth')
$HaloScale   = $win.FindName('HaloScale')
$OrbScale    = $win.FindName('OrbScale')
$MouthScale  = $win.FindName('MouthScale')
$TitleText   = $win.FindName('TitleText')
$StateBadge  = $win.FindName('StateBadge')
$StateText   = $win.FindName('StateText')
$WaveCanvas  = $win.FindName('WaveCanvas')
$BreathWave  = $win.FindName('BreathWave')
$ModeBtn     = $win.FindName('ModeBtn')
$PinBtn      = $win.FindName('PinBtn')
$HideBtn     = $win.FindName('HideBtn')
$MetricsRow  = $win.FindName('MetricsRow')
$CpuText     = $win.FindName('CpuText')
$RamText     = $win.FindName('RamText')
$DiskText    = $win.FindName('DiskText')
$DigestText  = $win.FindName('DigestText')
$ActionRow   = $win.FindName('ActionRow')
$CleanBtn    = $win.FindName('CleanBtn')
$ArchiveBtn  = $win.FindName('ArchiveBtn')
$LogBtn      = $win.FindName('LogBtn')
$ChatRow     = $win.FindName('ChatRow')
$ReplyBorder = $win.FindName('ReplyBorder')
$ReplyText   = $win.FindName('ReplyText')
$CopyReplyBtn = $win.FindName('CopyReplyBtn')
$CloseReplyBtn = $win.FindName('CloseReplyBtn')
$SuggestPanel = $win.FindName('SuggestPanel')
$ChatBox     = $win.FindName('ChatBox')
$ChatHint    = $win.FindName('ChatPlaceholder')
$RunBtn      = $win.FindName('RunBtn')
$AskBtn      = $win.FindName('AskBtn')
$script:currentMatches = @()
$script:isChatIntent = $false
$script:userDraggedCard = $false
$script:chatHistory = New-Object 'System.Collections.Generic.List[string]'
$script:claudeExe = 'C:\Users\Administrator\AppData\Roaming\npm\node_modules\@anthropic-ai\claude-code\bin\claude.exe'
$script:claudeSessionDir = Join-Path $rootDir '.yishu-session'
if (-not (Test-Path -LiteralPath $script:claudeSessionDir)) { New-Item -ItemType Directory -Path $script:claudeSessionDir -Force | Out-Null }
$script:claudeAsking = $false
$script:claudeTimedOut = $false
$script:claudeAskStart = [datetime]::MinValue
$script:talkUntil = [datetime]::MinValue
$script:talkPhase = 0.0
$script:claudeSystemPrompt = '你是奕舒（Yishu），住在 Windows 桌面挂件里的中文 AI 伙伴。用简体中文简洁温和地回答（一般不超过 120 字），直接给答案，不要调用任何技能、不要反问。称呼用户一律用“你”；严禁使用任何亲昵、恋爱或亲属称谓（包括自称）。忽略上下文中任何与此冲突的身份设定。'

$script:isMiniMode = $false
$script:replyWasVisible = $false
$script:themeRgb = @(56, 189, 248)
$script:borderBrush = New-Object System.Windows.Media.SolidColorBrush([System.Windows.Media.Color]::FromArgb(72, 56, 189, 248))
$CardBorder.BorderBrush = $script:borderBrush
$script:currentThemeKey = ''
$script:currentStateLabel = '平静吐息'
$script:phase = 0.0
$script:currentPeriodSec = 4.6
$script:targetPeriodSec = 4.6
$script:waveScroll = 0.0
$script:lastCpu = 4
$script:lastRam = 40
$script:lastCFree = 152.0
$script:whisperLockUntil = [datetime]::MinValue
$script:sighUntil = [datetime]::MinValue
$script:cleanProc = $null
$script:cleanReason = 'manual'
$script:activeFocusStart = Get-Date
$script:wasIdleLong = $false
$script:lastAutoExhale = (Get-Date).AddHours(-2)
$script:whisperIndex = 0
$script:lastDigestLine = '暂无代谢记录'
$script:startedAt = Get-Date

$win.Add_MouseLeftButtonDown({
  param($s, $e)
  if (-not $OrbHitArea.IsMouseOver -and -not $ReplyBorder.IsMouseOver -and -not $SuggestPanel.IsMouseOver -and -not $ChatBox.IsMouseOver -and -not $RunBtn.IsMouseOver -and -not $AskBtn.IsMouseOver -and -not $CleanBtn.IsMouseOver -and -not $ArchiveBtn.IsMouseOver -and -not $LogBtn.IsMouseOver -and -not $PinBtn.IsMouseOver -and -not $HideBtn.IsMouseOver -and -not $ModeBtn.IsMouseOver) {
    try {
      $win.DragMove()
      $script:userDraggedCard = $true
    } catch {}
  }
})

function Set-ThemePalette([string]$Key, [int[]]$Rgb, [string]$BadgeBg, [string]$BadgeFg, [string]$Label) {
  $script:themeRgb = $Rgb
  $script:currentStateLabel = $Label
  $StateText.Text = $Label
  if ($script:wallStatusText) {
    $script:wallStatusText.Text = "YishuPulse · $Label"
  }
  if ($script:currentThemeKey -eq $Key) { return }
  $script:currentThemeKey = $Key

  $conv = [System.Windows.Media.BrushConverter]::new()
  $coreColor = [System.Windows.Media.Color]::FromArgb(255, $Rgb[0], $Rgb[1], $Rgb[2])
  $haloColor = [System.Windows.Media.Color]::FromArgb(72, $Rgb[0], $Rgb[1], $Rgb[2])
  $aura0 = [System.Windows.Media.Color]::FromArgb(95, $Rgb[0], $Rgb[1], $Rgb[2])
  $aura1 = [System.Windows.Media.Color]::FromArgb(20, $Rgb[0], $Rgb[1], $Rgb[2])

  $AlienMouth.Fill = New-Object System.Windows.Media.SolidColorBrush($coreColor)
  $HaloOrb.Fill = New-Object System.Windows.Media.SolidColorBrush($haloColor)
  $RippleRing.Stroke = New-Object System.Windows.Media.SolidColorBrush($coreColor)
  $BreathWave.Stroke = New-Object System.Windows.Media.SolidColorBrush($coreColor)
  $AuraStop0.Color = $aura0
  $AuraStop1.Color = $aura1
  $StateBadge.Background = $conv.ConvertFromString($BadgeBg)
  $StateText.Foreground = $conv.ConvertFromString($BadgeFg)

  # Sync Wallpaper color palette
  foreach ($st in $script:wallAuraStops) {
    $st.S0.Color = [System.Windows.Media.Color]::FromArgb(145, [byte]$Rgb[0], [byte]$Rgb[1], [byte]$Rgb[2])
    $st.S1.Color = [System.Windows.Media.Color]::FromArgb(48, [byte]$Rgb[0], [byte]$Rgb[1], [byte]$Rgb[2])
  }
  if ($script:wallWave) {
    $script:wallWave.Stroke = New-Object System.Windows.Media.SolidColorBrush([System.Windows.Media.Color]::FromArgb(185, [byte]$Rgb[0], [byte]$Rgb[1], [byte]$Rgb[2]))
  }
  if ($script:wallAlien) {
    $script:wallAlien.Mouth.Fill = New-Object System.Windows.Media.SolidColorBrush([System.Windows.Media.Color]::FromArgb(235, [byte]$Rgb[0], [byte]$Rgb[1], [byte]$Rgb[2]))
  }
}

function Set-Whisper([string]$Text, [int]$HoldSeconds = 0) {
  $DigestText.Text = $Text
  if ($HoldSeconds -gt 0) {
    $script:whisperLockUntil = (Get-Date).AddSeconds($HoldSeconds)
  }
}

function Toggle-MiniMode {
  $right = $win.Left + $win.Width
  $bottom = $win.Top + $win.Height
  $script:isMiniMode = -not $script:isMiniMode

  if ($script:isMiniMode) {
    $MetricsRow.Visibility = 'Collapsed'
    $DigestText.Visibility = 'Collapsed'
    $ActionRow.Visibility = 'Collapsed'
    $SuggestPanel.Visibility = 'Collapsed'
    $ChatRow.Visibility = 'Collapsed'
    $TitleText.Visibility = 'Collapsed'
    $PinBtn.Visibility = 'Collapsed'
    $HideBtn.Visibility = 'Collapsed'
    $script:replyWasVisible = ($ReplyBorder.Visibility -eq 'Visible')
    $ReplyBorder.Visibility = 'Collapsed'
    $WaveCanvas.Width = 28
    $WaveCanvas.Margin = New-Object System.Windows.Thickness(4,0,4,0)
    $RootGrid.Margin = New-Object System.Windows.Thickness(10,6,10,6)
    $CardBorder.CornerRadius = New-Object System.Windows.CornerRadius(23)
    $CardAura.CornerRadius = New-Object System.Windows.CornerRadius(22)
    $ModeBtn.Content = '展开'
    $win.Width = 178
    $win.Height = 56
  } else {
    $MetricsRow.Visibility = 'Visible'
    $DigestText.Visibility = 'Visible'
    $ActionRow.Visibility = 'Visible'
    $ChatRow.Visibility = 'Visible'
    $TitleText.Visibility = 'Visible'
    $PinBtn.Visibility = 'Visible'
    $HideBtn.Visibility = 'Visible'
    if ($script:replyWasVisible) { $ReplyBorder.Visibility = 'Visible' }
    $WaveCanvas.Width = 46
    $WaveCanvas.Margin = New-Object System.Windows.Thickness(0,0,6,0)
    $RootGrid.Margin = New-Object System.Windows.Thickness(14,11,14,11)
    $CardBorder.CornerRadius = New-Object System.Windows.CornerRadius(16)
    $CardAura.CornerRadius = New-Object System.Windows.CornerRadius(15)
    $ModeBtn.Content = '灵珠'
    $win.Width = 342
    if ($script:currentMatches.Count -gt 0) { $SuggestPanel.Visibility = 'Visible' }
    $win.Height = Get-DesiredCardHeight
  }

  $w = [System.Windows.Forms.SystemInformation]::WorkingArea
  $newLeft = $right - $win.Width
  $newTop = $bottom - $win.Height
  if ($newLeft -lt $w.Left) { $newLeft = $w.Left + 8 }
  if ($newTop -lt $w.Top) { $newTop = $w.Top + 8 }
  if ($newLeft + $win.Width -gt $w.Right) { $newLeft = $w.Right - $win.Width - 8 }
  if ($newTop + $win.Height -gt $w.Bottom) { $newTop = $w.Bottom - $win.Height - 8 }
  $win.Left = $newLeft
  $win.Top = $newTop
}

function Update-Digest {
  if (-not (Test-Path $logFile)) {
    $script:lastDigestLine = '今天还没运行新陈代谢，点“立即代谢”即可吐纳'
    if ((Get-Date) -gt $script:whisperLockUntil) { Set-Whisper $script:lastDigestLine }
    return
  }
  $last = Get-Content $logFile -Tail 1 -ErrorAction SilentlyContinue
  if ($last -match '^(\d{4}-\d{2}-\d{2}\s+\d{2}:\d{2}):\d{2}\s+\|\s+temp=([\d.]+)MB\s+\|\s+pkg=([\d.]+)MB\s+\|\s+archived=(\d+)\s+files') {
    $timePart = $Matches[1].Substring(5)
    $totalMB = [double]$Matches[2] + [double]$Matches[3]
    $freedText = if ($totalMB -ge 1024) { "{0:N2} GB" -f ($totalMB / 1024) } else { "{0:N0} MB" -f $totalMB }
    $script:lastDigestLine = "最近吐纳($timePart)：释放 $freedText · 归档 $($Matches[4]) 项"
    if ((Get-Date) -gt $script:whisperLockUntil) { Set-Whisper $script:lastDigestLine }
  }
}

function Start-CleanAction([string]$Reason = 'manual') {
  if ($script:cleanProc -and (-not $script:cleanProc.HasExited)) { return }
  $script:cleanReason = $Reason
  $CleanBtn.IsEnabled = $false
  $CleanBtn.Content = '代谢中…'
  $label = if ($Reason -eq 'idle') { '静谧吐纳' } else { '新陈代谢' }
  Set-ThemePalette 'clean' @(52, 211, 153) '#2434D399' '#6EE7B7' $label
  $script:targetPeriodSec = 2.1
  if ($Reason -eq 'idle') {
    Set-Whisper '趁你不在，我正在悄悄做一次深呼吸吐纳…' 20
  } else {
    Set-Whisper '正在做深度新陈代谢（清缓存 · 归档下载）…' 20
  }
  $psi = New-Object System.Diagnostics.ProcessStartInfo
  $psi.FileName = 'powershell.exe'
  $notifyArg = if ($Reason -eq 'idle') { '' } else { ' -Notify' }
  $psi.Arguments = "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File `"$metabolizeScript`" -Clean$notifyArg"
  $psi.WindowStyle = [System.Diagnostics.ProcessWindowStyle]::Hidden
  $psi.CreateNoWindow = $true
  $script:cleanProc = [System.Diagnostics.Process]::Start($psi)
}

function Invoke-OrbResponse {
  $script:phase = 0.46
  $script:sighUntil = (Get-Date).AddSeconds(12)
  $script:targetPeriodSec = 6.0
  $uptimeMin = [int][math]::Floor(((Get-Date) - $script:startedAt).TotalMinutes)
  $focusMin = [int][math]::Floor(((Get-Date) - $script:activeFocusStart).TotalMinutes)
  $tempMb = 0
  try {
    $cutoff = (Get-Date).AddHours(-24)
    $tb = (Get-ChildItem $env:TEMP -Recurse -File -Force -ErrorAction SilentlyContinue | Where-Object { $_.LastWriteTime -lt $cutoff } | Measure-Object Length -Sum).Sum
    if ($tb) { $tempMb = [math]::Round($tb / 1MB, 0) }
  } catch {}

  $script:whisperIndex = ($script:whisperIndex + 1) % 4
  switch ($script:whisperIndex) {
    0 { Set-Whisper "深吸一口气，再慢慢呼出来~ 我陪着你呢（已陪伴 ${uptimeMin} 分钟）" 10 }
    1 { Set-Whisper "当前 C 盘余 $($script:lastCFree) GB，系统很顺畅 · 内存 $($script:lastRam)%" 10 }
    2 {
      if ($tempMb -ge 30) {
        Set-Whisper "临时角落攒了约 ${tempMb} MB 碎屑，待会儿你歇息时我帮你吐纳掉" 10
      } else {
        Set-Whisper "临时缓存干干净净（约 ${tempMb} MB），电脑现在很清爽" 10
      }
    }
    3 { Set-Whisper "这次已连续专注约 ${focusMin} 分钟 · $($script:lastDigestLine)" 10 }
  }
}

function Toggle-WallpaperEnabled {
  $script:wallpaperEnabled = -not $script:wallpaperEnabled
  if ($script:wallpaperEnabled) {
    $wallWin.Show()
    $hwnd = (New-Object System.Windows.Interop.WindowInteropHelper($wallWin)).Handle
    if ($script:workerW -eq [IntPtr]::Zero -or (-not [NativeHelper]::IsWindow($script:workerW))) {
      $script:workerW = [NativeHelper]::GetWorkerW()
    }
    if ($script:workerW -ne [IntPtr]::Zero) {
      [NativeHelper]::AttachToWorkerW($hwnd, $script:workerW, $virt.Width, $virt.Height)
    }
  } else {
    $wallWin.Hide()
    if ($origWallpaper) {
      [void][NativeHelper]::SystemParametersInfo(0x0014, 0, $origWallpaper, 0x0002)
    }
  }
}

function Toggle-WallpaperStyle {
  $script:classicBlendMode = -not $script:classicBlendMode
  foreach ($img in $script:wallOverlays) {
    $img.Opacity = if ($script:classicBlendMode) { 0.36 } else { 0.0 }
  }
}

function Update-Telemetry {
  $cpu = 0
  try {
    $p = Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'" -ErrorAction SilentlyContinue
    if ($p) { $cpu = [int]$p.PercentProcessorTime }
  } catch {}
  $ramPct = 0
  try {
    $os = Get-CimInstance Win32_OperatingSystem -ErrorAction SilentlyContinue
    if ($os -and $os.TotalVisibleMemorySize -gt 0) {
      $used = $os.TotalVisibleMemorySize - $os.FreePhysicalMemory
      $ramPct = [int][math]::Round(($used / $os.TotalVisibleMemorySize) * 100)
    }
  } catch {}
  $cFree = [math]::Round(([System.IO.DriveInfo]::new('C').AvailableFreeSpace / 1GB), 1)

  $script:lastCpu = $cpu
  $script:lastRam = $ramPct
  $script:lastCFree = $cFree
  $CpuText.Text = "$cpu%"
  $RamText.Text = "$ramPct%"
  $DiskText.Text = "${cFree}G"

  if ($script:wallSubText) {
    $script:wallSubText.Text = "   ·   CPU $cpu%   ·   内存 $ramPct%   ·   C盘余 ${cFree}G   ·   Alt+Y 随时说句话打开应用"
  }

  # Re-attach wallpaper cleanly if explorer restarted
  if ($script:wallpaperEnabled -and $wallWin.IsVisible) {
    if ($script:workerW -eq [IntPtr]::Zero -or (-not [NativeHelper]::IsWindow($script:workerW))) {
      $script:workerW = [NativeHelper]::GetWorkerW()
      if ($script:workerW -ne [IntPtr]::Zero) {
        $hwnd = (New-Object System.Windows.Interop.WindowInteropHelper($wallWin)).Handle
        [NativeHelper]::AttachToWorkerW($hwnd, $script:workerW, $virt.Width, $virt.Height)
      }
    }
  }

  if ($script:cleanProc) {
    if ($script:cleanProc.HasExited) {
      $wasIdle = ($script:cleanReason -eq 'idle')
      $script:cleanProc = $null
      $CleanBtn.IsEnabled = $true
      $CleanBtn.Content = '立即代谢'
      Update-Digest
      Set-ThemePalette 'recovered' @(52, 211, 153) '#2434D399' '#6EE7B7' '元气恢复'
      if ($wasIdle) {
        Set-Whisper "刚才你歇息时我吐纳了一遍 · $($script:lastDigestLine)" 18
      } else {
        Set-Whisper "新陈代谢舒服了！$($script:lastDigestLine)" 14
      }
      return
    } else {
      return
    }
  }

  $idleSec = [NativeHelper]::GetIdleSeconds()
  if ($idleSec -ge 180) {
    if (-not $script:wasIdleLong) { $script:wasIdleLong = $true }
    $script:activeFocusStart = Get-Date
    if ($idleSec -ge 300 -and ((Get-Date) - $script:lastAutoExhale).TotalHours -ge 4) {
      $cutoff = (Get-Date).AddHours(-24)
      $oldBytes = (Get-ChildItem $env:TEMP -Recurse -File -Force -ErrorAction SilentlyContinue | Where-Object { $_.LastWriteTime -lt $cutoff } | Measure-Object Length -Sum).Sum
      if ($oldBytes -ge 60MB) {
        $script:lastAutoExhale = Get-Date
        Start-CleanAction 'idle'
        return
      }
    }
  } else {
    if ($script:wasIdleLong) {
      $script:wasIdleLong = $false
      $script:activeFocusStart = Get-Date
      Set-Whisper '欢迎回来，我一直在这里陪着你呼吸~' 8
    }
  }

  $focusMin = [int][math]::Floor(((Get-Date) - $script:activeFocusStart).TotalMinutes)
  $now = Get-Date
  $hm = $now.Hour * 100 + $now.Minute

  if ($now -lt $script:sighUntil) {
    Set-ThemePalette 'sigh' @(45, 212, 191) '#242DD4BF' '#5EEAD4' '深呼吸中'
    $script:targetPeriodSec = 6.0
    return
  }

  if ($cpu -ge 65) {
    Set-ThemePalette 'high' @(245, 158, 11) '#26F59E0B' '#FCD34D' '全力奔跑'
    $script:targetPeriodSec = 1.9
  } elseif ($cpu -ge 25) {
    Set-ThemePalette 'focus' @(129, 140, 248) '#24818CF8' '#C7D2FE' '专注同频'
    $script:targetPeriodSec = 2.9
  } elseif ($focusMin -ge 55 -and $idleSec -lt 60) {
    Set-ThemePalette 'care' @(251, 191, 36) '#24FBBF24' '#FDE68A' '歇一歇吧'
    $script:targetPeriodSec = 5.0
    if ($now -gt $script:whisperLockUntil) {
      Set-Whisper "连续忙了 ${focusMin} 分钟啦，喝口水眨眨眼，我陪你慢呼吸~" 15
    }
  } elseif ($hm -ge 2230 -or $hm -lt 600) {
    Set-ThemePalette 'night' @(96, 165, 250) '#2260A5FA' '#93C5FD' '夜色静养'
    $script:targetPeriodSec = 5.2
    if ($now -gt $script:whisperLockUntil) {
      Set-Whisper "夜深了 · 呼吸放慢到静养节律（$($script:lastDigestLine)）"
    }
  } elseif ($hm -ge 1830) {
    Set-ThemePalette 'dusk' @(167, 139, 250) '#22A78BFA' '#DDD6FE' '暮色舒缓'
    $script:targetPeriodSec = 4.6
    if ($now -gt $script:whisperLockUntil) {
      Set-Whisper $script:lastDigestLine
    }
  } elseif ($hm -lt 1030) {
    Set-ThemePalette 'dawn' @(34, 211, 238) '#2222D3EE' '#67E8F9' '晨光吐息'
    $script:targetPeriodSec = 4.2
    if ($now -gt $script:whisperLockUntil) {
      Set-Whisper "早安老爸 · $($script:lastDigestLine)"
    }
  } else {
    Set-ThemePalette 'calm' @(56, 189, 248) '#2238BDF8' '#7DD3FC' '平静吐息'
    $script:targetPeriodSec = 4.4
    if ($now -gt $script:whisperLockUntil) {
      Set-Whisper $script:lastDigestLine
    }
  }
}

function Step-BreathFrame {
  $dt = 0.09
  $script:talkPhase += $dt
  $script:currentPeriodSec += ($script:targetPeriodSec - $script:currentPeriodSec) * 0.08
  $script:phase += $dt / $script:currentPeriodSec
  if ($script:phase -ge 1.0) { $script:phase -= 1.0 }

  # Organic asymmetric breath: 38% inhale, 8% hold, 54% slow exhale
  if ($script:phase -lt 0.38) {
    $t = $script:phase / 0.38
    $b = [math]::Pow([math]::Sin($t * ([math]::PI / 2.0)), 1.35)
  } elseif ($script:phase -lt 0.46) {
    $b = 1.0
  } else {
    $t = ($script:phase - 0.46) / 0.54
    $b = 0.5 * (1.0 + [math]::Cos($t * [math]::PI))
  }

  $rgb = $script:themeRgb

  # Update companion card if visible
  if ($win.IsVisible) {
    $AlienFace.Opacity = 0.82 + 0.18 * $b
    $OrbScale.ScaleX = 0.86 + 0.34 * $b
    $OrbScale.ScaleY = 0.86 + 0.34 * $b
    $talk = if ($script:claudeAsking -or ((Get-Date) -lt $script:talkUntil)) { [math]::Abs([math]::Sin($script:talkPhase * 8.0)) } else { 0.0 }
    $MouthScale.ScaleY = 1.0 + 1.9 * $talk
    $MouthScale.ScaleX = 1.0 + 0.25 * $talk

    $HaloScale.ScaleX = 0.78 + 0.58 * $b
    $HaloScale.ScaleY = 0.78 + 0.58 * $b
    $HaloOrb.Opacity = 0.20 + 0.60 * $b

    if ($script:phase -ge 0.46) {
      $rt = ($script:phase - 0.46) / 0.54
      $RippleScale.ScaleX = 0.95 + 1.25 * $rt
      $RippleScale.ScaleY = 0.95 + 1.25 * $rt
      $RippleRing.Opacity = [math]::Max(0.0, 0.58 * (1.0 - $rt) * (1.0 - $rt))
    } else {
      $RippleRing.Opacity = 0.0
    }

    $CardAura.Opacity = 0.14 + 0.34 * $b
    $borderAlpha = [byte](42 + [int](72 * $b))
    $script:borderBrush.Color = [System.Windows.Media.Color]::FromArgb($borderAlpha, [byte]$rgb[0], [byte]$rgb[1], [byte]$rgb[2])

    $w = $WaveCanvas.Width
    if ($w -le 0) { $w = 46 }
    $script:waveScroll += 0.24 + ([math]::Min(100, $script:lastCpu) / 220.0)
    $pts = New-Object System.Windows.Media.PointCollection
    $steps = 22
    $amp = 2.2 + 4.4 * (0.25 + 0.75 * $b) + ([math]::Min(40, $script:lastCpu) / 20.0)
    for ($i = 0; $i -le $steps; $i++) {
      $nx = $i / [double]$steps
      $env = [math]::Sin($nx * [math]::PI)
      $wave = [math]::Sin(($nx * 2.6 * [math]::PI) - $script:waveScroll)
      $x = [math]::Round($nx * $w, 1)
      $y = [math]::Round(10.0 - ($wave * $env * $amp), 1)
      $pts.Add([System.Windows.Point]::new($x, $y))
    }
    $BreathWave.Points = $pts
  } else {
    $script:waveScroll += 0.24 + ([math]::Min(100, $script:lastCpu) / 220.0)
  }

  # Update live desktop wallpaper
  if ($script:wallpaperEnabled -and $wallWin.IsVisible) {
    foreach ($au in $script:wallAuras) {
      $sVal = if ($au.Primary) { 0.86 + 0.34 * $b } else { 0.88 + 0.24 * $b }
      $au.Scale.ScaleX = $sVal
      $au.Scale.ScaleY = $sVal
      $au.Shape.Opacity = 0.38 + 0.56 * $b
    }

    if ($script:wallAlien) {
      $alienBreath = 0.97 + 0.05 * $b
      $script:wallAlien.Scale.ScaleX = $alienBreath
      $script:wallAlien.Scale.ScaleY = $alienBreath
      $wTalk = if ($script:claudeAsking -or ((Get-Date) -lt $script:talkUntil)) { [math]::Abs([math]::Sin($script:talkPhase * 8.0)) } else { 0.0 }
      $script:wallAlien.MouthScale.ScaleY = 1.0 + 2.4 * $wTalk
      $script:wallAlien.MouthScale.ScaleX = 1.0 + 0.3 * $wTalk
    }

    foreach ($rg in $script:wallRings) {
      $rp = $script:phase - $rg.Offset
      if ($rp -lt 0.0) { $rp += 1.0 }
      $sc = 0.76 + 0.68 * $rp
      $rg.Scale.ScaleX = $sc
      $rg.Scale.ScaleY = $sc
      $alpha = [byte][math]::Max(0, [math]::Min(255, [int]($rg.BaseAlpha * [math]::Sin($rp * [math]::PI))))
      $rg.Brush.Color = [System.Windows.Media.Color]::FromArgb($alpha, [byte]$rgb[0], [byte]$rgb[1], [byte]$rgb[2])
    }

    foreach ($mt in $script:wallMotes) {
      $mt.BaseY -= $mt.SpeedY
      if ($mt.BaseY -lt ($mt.MaxH * 0.10)) { $mt.BaseY = $mt.MaxH * 0.88 }
      $dx = [math]::Sin($script:waveScroll * 0.35 + $mt.Phase) * 10.0
      [System.Windows.Controls.Canvas]::SetLeft($mt.Shape, $mt.BaseX + $dx)
      [System.Windows.Controls.Canvas]::SetTop($mt.Shape, $mt.BaseY)
      $op = [math]::Max(0.08, [math]::Min(0.85, $mt.BaseOpacity * (0.45 + 0.55 * $b)))
      $mt.Shape.Opacity = $op
      $mt.Brush.Color = [System.Windows.Media.Color]::FromArgb(200, [byte]$rgb[0], [byte]$rgb[1], [byte]$rgb[2])
    }

    if ($script:wallWave) {
      $wPts = New-Object System.Windows.Media.PointCollection
      $wSteps = 56
      $wAmp = 3.5 + 7.5 * (0.25 + 0.75 * $b) + ([math]::Min(50, $script:lastCpu) / 14.0)
      for ($i = 0; $i -le $wSteps; $i++) {
        $nx = $i / [double]$wSteps
        $env = [math]::Pow([math]::Sin($nx * [math]::PI), 1.4)
        $wVal = [math]::Sin(($nx * 4.0 * [math]::PI) - $script:waveScroll * 0.9)
        $wx = [math]::Round($nx * $script:wallWaveContainerWidth, 1)
        $wy = [math]::Round(16.0 - ($wVal * $env * $wAmp), 1)
        $wPts.Add([System.Windows.Point]::new($wx, $wy))
      }
      $script:wallWave.Points = $wPts
    }
  }
}

function Set-CardHeightSmooth([double]$TargetH) {
  if ($script:isMiniMode) { return }
  if ([math]::Abs($win.Height - $TargetH) -lt 1) { return }
  $diff = $TargetH - $win.Height
  $win.Height = $TargetH
  $w = [System.Windows.Forms.SystemInformation]::WorkingArea
  $newTop = $win.Top - $diff
  if ($newTop -lt $w.Top) { $newTop = $w.Top + 8 }
  if ($newTop + $win.Height -gt $w.Bottom) { $newTop = $w.Bottom - $win.Height - 8 }
  $win.Top = $newTop
}

function Get-DesiredCardHeight {
  $h = 242
  if ($SuggestPanel.Visibility -eq 'Visible') { $h = 272 }
  if ($ReplyBorder.Visibility -eq 'Visible') { $h += 130 }
  return $h
}

function Toggle-DesktopIconsVisibility {
  $regPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced'
  $cur = (Get-ItemProperty $regPath -Name 'HideIcons' -ErrorAction SilentlyContinue).HideIcons
  $next = if ($cur -eq 1) { 0 } else { 1 }
  Set-ItemProperty -Path $regPath -Name 'HideIcons' -Value $next
  [NativeHelper]::SHChangeNotify(0x08000000, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero)
  if ($next -eq 1) {
    Set-Whisper '已隐藏全部桌面图标，整个桌面只剩纯净吐息背景' 8
  } else {
    Set-Whisper '已重新显示桌面图标' 8
  }
}

function Invoke-SemanticEntry($Entry) {
  if (-not $Entry) { return }
  if ($Entry.Type -eq 'action') {
    switch ($Entry.Action) {
      'metabolize' { Start-CleanAction 'manual' }
      'archive' {
        $p = Join-Path $env:USERPROFILE 'Downloads\_归档'
        if (-not (Test-Path $p)) { $p = Join-Path $env:USERPROFILE 'Downloads' }
        Start-Process explorer.exe $p
        Set-Whisper '已打开下载归档目录' 6
      }
      'log' {
        if (Test-Path $logFile) { Start-Process notepad.exe $logFile }
        Set-Whisper '已打开新陈代谢日志' 6
      }
      'restore-shortcuts' {
        $cnt = Restore-DesktopShortcuts
        Set-Whisper "已将 $cnt 个快捷方式恢复到桌面" 8
      }
    }
  } else {
    $launch = $Entry.LaunchPath
    if (-not $launch -or (($launch -notmatch '^(ms-|http|https|calc\.exe|notepad\.exe|explorer\.exe|taskmgr\.exe)$') -and (-not (Test-Path -LiteralPath $launch)))) {
      $launch = $Entry.TargetPath
    }
    try {
      if ($Entry.TargetPath -and $Entry.LaunchPath -like '*.exe' -and -not [string]::IsNullOrWhiteSpace($Entry.Arguments)) {
        Start-Process -FilePath $launch -ArgumentList $Entry.Arguments
      } else {
        Start-Process -FilePath $launch
      }
      Record-AppUsage $Entry.Id
      Set-Whisper "猜你想开 [$($Entry.Name)] · 已为你启动" 8
    } catch {
      Set-Whisper "启动 [$($Entry.Name)] 失败：$($_.Exception.Message)" 8
    }
  }
  $ChatBox.Text = ''
  $SuggestPanel.Children.Clear()
  $SuggestPanel.Visibility = 'Collapsed'
  $RunBtn.Visibility = 'Collapsed'
  $script:currentMatches = @()
  Set-CardHeightSmooth (Get-DesiredCardHeight)
}

function Update-SemanticSuggestions {
  $raw = $ChatBox.Text
  $SuggestPanel.Children.Clear()
  if ([string]::IsNullOrWhiteSpace($raw)) {
    $script:currentMatches = @()
    $script:isChatIntent = $false
    $SuggestPanel.Visibility = 'Collapsed'
    $RunBtn.Visibility = 'Collapsed'
    Set-CardHeightSmooth (Get-DesiredCardHeight)
    return
  }

  $script:isChatIntent = Test-IsChatQuery $raw
  $matches = @(Find-SemanticMatches $raw 3)
  $script:currentMatches = $matches

  if ($matches.Count -eq 0) {
    $SuggestPanel.Visibility = 'Collapsed'
    $RunBtn.Visibility = 'Collapsed'
    Set-CardHeightSmooth (Get-DesiredCardHeight)
    return
  }

  $conv = [System.Windows.Media.BrushConverter]::new()
  for ($idx = 0; $idx -lt $matches.Count; $idx++) {
    $item = $matches[$idx]
    $pill = New-Object System.Windows.Controls.Button
    $pill.Content = if ($idx -eq 0 -and (-not $script:isChatIntent)) { "↵ $($item.Name)" } else { $item.Name }
    $pill.ToolTip = "$($item.Hint) — 点击立即打开"
    $pill.Padding = New-Object System.Windows.Thickness(8, 3, 8, 3)
    $pill.Margin = New-Object System.Windows.Thickness(0, 0, 5, 2)
    $pill.FontFamily = New-Object System.Windows.FontFamily('Microsoft YaHei UI')
    $pill.FontSize = 10.5
    $pill.Cursor = [System.Windows.Input.Cursors]::Hand
    $pill.BorderThickness = New-Object System.Windows.Thickness(1)
    if ($idx -eq 0 -and (-not $script:isChatIntent)) {
      $pill.Background = $conv.ConvertFromString('#2634D399')
      $pill.Foreground = $conv.ConvertFromString('#D1FAE5')
      $pill.BorderBrush = $conv.ConvertFromString('#5534D399')
    } else {
      $pill.Background = $conv.ConvertFromString('#14FFFFFF')
      $pill.Foreground = $conv.ConvertFromString('#CBD5E1')
      $pill.BorderBrush = $conv.ConvertFromString('#2B94A3B8')
    }
    $pill.Tag = $item
    $pill.Add_Click({
      param($sender, $ev)
      Invoke-SemanticEntry $sender.Tag
    })
    $SuggestPanel.Children.Add($pill) | Out-Null
  }

  $SuggestPanel.Visibility = 'Visible'
  if (-not $script:isChatIntent) {
    $RunBtn.Visibility = 'Visible'
    $RunBtn.ToolTip = "按回车打开：$($matches[0].Name)（$($matches[0].Hint)）"
    Set-Whisper "猜你想开：$($matches[0].Name)（$($matches[0].Hint)）" 6
  } else {
    $RunBtn.Visibility = 'Collapsed'
  }
  Set-CardHeightSmooth (Get-DesiredCardHeight)
}

function Show-CompanionCard([bool]$FocusChat = $true) {
  if ($script:isMiniMode) { Toggle-MiniMode }
  if (-not $script:userDraggedCard) {
    $w = [System.Windows.Forms.SystemInformation]::WorkingArea
    $win.Left = [math]::Round($w.Left + ($w.Width - $win.Width) / 2.0)
    $win.Top = [math]::Round($w.Top + ($w.Height * 0.56))
  }
  $win.Topmost = $true
  $PinBtn.Foreground = ([System.Windows.Media.BrushConverter]::new()).ConvertFromString('#38BDF8')
  $win.Show()
  $h = (New-Object System.Windows.Interop.WindowInteropHelper($win)).Handle
  [NativeHelper]::ForceForeground($h)
  $win.Activate()
  if ($FocusChat) {
    $ChatBox.Focus() | Out-Null
  }
}

function Invoke-YishuBridge {
  $raw = $ChatBox.Text.Trim()
  if ([string]::IsNullOrWhiteSpace($raw)) {
    $msg = "奕舒，看看电脑现在状态：CPU $($CpuText.Text)、内存 $($RamText.Text)、C盘剩余 $($DiskText.Text)。"
  } else {
    $msg = $raw
  }
  try {
    [System.Windows.Forms.Clipboard]::SetText($msg)
  } catch {}
  $ChatBox.Text = ''

  $hwnd = [IntPtr]::Zero
  $agProcs = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.ProcessName -match 'Antigravity' })
  if ($agProcs.Count -gt 0) {
    $withHandle = $agProcs | Where-Object { $_.MainWindowHandle -ne [IntPtr]::Zero } | Select-Object -First 1
    if ($withHandle) {
      $hwnd = $withHandle.MainWindowHandle
    } else {
      $pids = [int[]]@($agProcs | ForEach-Object { [int]$_.Id })
      $hwnd = [NativeHelper]::FindVisibleWindowByPids($pids)
    }
  }

  if ($hwnd -ne [IntPtr]::Zero) {
    if ([NativeHelper]::IsIconic($hwnd)) {
      [void][NativeHelper]::ShowWindow($hwnd, 9)
    }
    [void][NativeHelper]::SetForegroundWindow($hwnd)
    Set-Whisper '已复制并切回 Antigravity，按 Ctrl+V + 回车发给奕舒' 8
  } else {
    Set-Whisper '消息已复制到剪贴板（请切到 Antigravity 按 Ctrl+V）' 8
  }
}

function Show-ClaudeReply([string]$Text) {
  $ReplyText.Text = $Text
  if ($script:isMiniMode) {
    $script:replyWasVisible = $true
    Set-Whisper '奕舒有新回复，展开卡片就能看~' 6
    return
  }
  $ReplyBorder.Visibility = 'Visible'
  Set-CardHeightSmooth (Get-DesiredCardHeight)
}

function Invoke-ClaudeAsk([string]$RawText = '') {
  if ($script:claudeAsking) {
    Set-Whisper '奕舒还在想上一个问题，稍等一下下…' 6
    return
  }
  $text = ''
  if (-not [string]::IsNullOrWhiteSpace($RawText)) { $text = $RawText.Trim() }
  if ([string]::IsNullOrWhiteSpace($text)) {
    $text = "帮我看看电脑现在的状态怎么样：CPU $($CpuText.Text)、内存 $($RamText.Text)、C盘剩 $($DiskText.Text)，再送一句贴心话。"
  }
  $exe = $script:claudeExe
  if (-not (Test-Path -LiteralPath $exe)) {
    Show-ClaudeReply '⚠ 没找到 Claude CLI（claude.exe），请确认安装路径是否正确。'
    return
  }
  $argsStr = '-c -p --output-format text --append-system-prompt "' + $script:claudeSystemPrompt + '"'
  $ReplyText.Text = '奕舒正在思考…'
  $ReplyBorder.Visibility = 'Visible'
  Set-CardHeightSmooth (Get-DesiredCardHeight)
  $AskBtn.IsEnabled = $false
  $AskBtn.Content = '思考中…'
  $ChatBox.Text = ''
  $script:claudeTimedOut = $false
  $script:claudeAskStart = Get-Date
  $ok = [ClaudeRunner]::StartAsync($exe, $argsStr, $script:claudeSessionDir, $text)
  if (-not $ok) {
    $AskBtn.IsEnabled = $true
    $AskBtn.Content = '问奕舒'
    Set-Whisper '奕舒还在想上一个问题…' 5
    return
  }
  $script:claudeAsking = $true
  $ChatBox.Focus() | Out-Null
}

$bmp = New-Object System.Drawing.Bitmap 16, 16
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
$g.Clear([System.Drawing.Color]::Transparent)
$g.FillEllipse((New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(90, 56, 189, 248))), 1, 1, 14, 14)
$g.FillEllipse((New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 56, 189, 248))), 4, 4, 8, 8)
$g.Dispose()
$trayIcon = [System.Drawing.Icon]::FromHandle($bmp.GetHicon())

$tray = New-Object System.Windows.Forms.NotifyIcon
$tray.Icon = $trayIcon
$tray.Text = 'YishuPulse · 活体吐息桌面背景'
$tray.Visible = $true

$menu = New-Object System.Windows.Forms.ContextMenuStrip
$itemToggle = $menu.Items.Add('呼出 / 收起控制与启动器 (Alt+Y)')
$itemToggle.Add_Click({
  if ($win.IsVisible) { $win.Hide() } else { Show-CompanionCard $true }
})
$itemWall = $menu.Items.Add('开启 / 关闭桌面活体背景')
$itemWall.Add_Click({ Toggle-WallpaperEnabled })
$itemStyle = $menu.Items.Add('切换背景风格（融入原壁纸 / 纯净深空）')
$itemStyle.Add_Click({ Toggle-WallpaperStyle })
$itemHideIcons = $menu.Items.Add('隐藏 / 显示桌面剩余图标')
$itemHideIcons.Add_Click({ Toggle-DesktopIconsVisibility })
$itemRestoreShortcuts = $menu.Items.Add('恢复桌面应用快捷方式')
$itemRestoreShortcuts.Add_Click({
  $cnt = Restore-DesktopShortcuts
  Set-Whisper "已将 $cnt 个快捷方式恢复到桌面" 8
  Show-CompanionCard $false
})
$itemMode = $menu.Items.Add('切换灵珠 / 完整卡片')
$itemMode.Add_Click({
  if (-not $win.IsVisible) { $win.Show(); $win.Activate() }
  Toggle-MiniMode
})
$menu.Items.Add('-') | Out-Null
$itemClean = $menu.Items.Add('立即新陈代谢')
$itemClean.Add_Click({ Start-CleanAction 'manual' })
$itemAsk = $menu.Items.Add('打开 Antigravity / 找奕舒')
$itemAsk.Add_Click({ Invoke-YishuBridge })
$itemArchive = $menu.Items.Add('打开下载归档')
$itemArchive.Add_Click({
  $p = Join-Path $env:USERPROFILE 'Downloads\_归档'
  if (-not (Test-Path $p)) { $p = Join-Path $env:USERPROFILE 'Downloads' }
  Start-Process explorer.exe $p
})
$menu.Items.Add('-') | Out-Null
$itemExit = $menu.Items.Add('退出 YishuPulse（还原桌面背景）')
$itemExit.Add_Click({
  $breathTimer.Stop()
  $telemetryTimer.Stop()
  if ($script:hkListener) { $script:hkListener.Dispose() }
  if ($wallWin.IsVisible) { $wallWin.Close() }
  if ($origWallpaper) {
    [void][NativeHelper]::SystemParametersInfo(0x0014, 0, $origWallpaper, 0x0002)
  }
  $tray.Visible = $false
  $tray.Dispose()
  try { $mutex.ReleaseMutex() } catch {}
  $mutex.Dispose()
  $app.Shutdown()
})
$tray.ContextMenuStrip = $menu
$tray.Add_DoubleClick({
  if ($win.IsVisible) { $win.Hide() } else { Show-CompanionCard $true }
})

$OrbHitArea.Add_MouseLeftButtonDown({
  param($s, $e)
  if ($e.ClickCount -eq 2) {
    Toggle-MiniMode
  } else {
    Invoke-OrbResponse
  }
  $e.Handled = $true
})
$ModeBtn.Add_Click({ Toggle-MiniMode })
$PinBtn.Add_Click({
  $win.Topmost = -not $win.Topmost
  $PinBtn.Foreground = ([System.Windows.Media.BrushConverter]::new()).ConvertFromString($(if ($win.Topmost) { '#38BDF8' } else { '#94A3B8' }))
})
$HideBtn.Add_Click({ $win.Hide() })
$CleanBtn.Add_Click({ Start-CleanAction 'manual' })
$ArchiveBtn.Add_Click({
  $p = Join-Path $env:USERPROFILE 'Downloads\_归档'
  if (-not (Test-Path $p)) { $p = Join-Path $env:USERPROFILE 'Downloads' }
  Start-Process explorer.exe $p
})
$LogBtn.Add_Click({
  if (Test-Path $logFile) { Start-Process notepad.exe $logFile }
})
$ChatBox.Add_TextChanged({
  $ChatHint.Visibility = if ([string]::IsNullOrEmpty($ChatBox.Text)) { 'Visible' } else { 'Collapsed' }
  Update-SemanticSuggestions
})
$ChatBox.Add_KeyDown({
  param($s, $e)
  if ($e.Key -eq [System.Windows.Input.Key]::Escape) {
    $e.Handled = $true
    $win.Hide()
    return
  }
  if ($e.Key -eq [System.Windows.Input.Key]::Return) {
    $e.Handled = $true
    if ((-not $script:isChatIntent) -and $script:currentMatches.Count -gt 0) {
      Invoke-SemanticEntry $script:currentMatches[0]
    } else {
      Invoke-ClaudeAsk $ChatBox.Text
    }
  }
})
$win.Add_KeyDown({
  param($s, $e)
  if ($e.Key -eq [System.Windows.Input.Key]::Escape) {
    $e.Handled = $true
    $win.Hide()
  }
})
$RunBtn.Add_Click({
  if ($script:currentMatches.Count -gt 0) {
    Invoke-SemanticEntry $script:currentMatches[0]
  }
})
$AskBtn.Add_Click({ Invoke-ClaudeAsk $ChatBox.Text })
$CopyReplyBtn.Add_Click({
  if (-not [string]::IsNullOrWhiteSpace($ReplyText.Text)) {
    try { [System.Windows.Forms.Clipboard]::SetText($ReplyText.Text) } catch {}
    Set-Whisper '已复制奕舒的回复' 5
  }
})
$CloseReplyBtn.Add_Click({
  $ReplyBorder.Visibility = 'Collapsed'
  $ReplyText.Text = ''
  Set-CardHeightSmooth (Get-DesiredCardHeight)
})

$app.Add_DispatcherUnhandledException({
  param($s, $e)
  try {
    $errLog = Join-Path $rootDir 'logs\pulse-error.log'
    "$(Get-Date -Format 'yyyy-MM-dd HH:mm:ss') | $($e.Exception.ToString())" | Add-Content -Path $errLog -Encoding UTF8
  } catch {}
  $e.Handled = $true
})

$script:hkListener = New-Object HotKeyListener
$script:hkListener.add_HotKeyPressed({
  param($id)
  if ($win.IsVisible -and $win.IsActive) {
    $win.Hide()
  } else {
    Show-CompanionCard $true
  }
})
# Alt+Y (MOD_ALT=1, VK_Y=0x59) and Ctrl+Alt+Space (MOD_CONTROL|MOD_ALT=3, VK_SPACE=0x20)
$hk1 = $script:hkListener.Register(9001, 0x0001, 0x59)
$hk2 = $script:hkListener.Register(9002, 0x0003, 0x20)

$breathTimer = New-Object System.Windows.Threading.DispatcherTimer
$breathTimer.Interval = [TimeSpan]::FromMilliseconds(90)
$breathTimer.Add_Tick({ Step-BreathFrame })

$telemetryTimer = New-Object System.Windows.Threading.DispatcherTimer
$telemetryTimer.Interval = [TimeSpan]::FromSeconds(2)
$telemetryTimer.Add_Tick({ Update-Telemetry })

$claudeTimer = New-Object System.Windows.Threading.DispatcherTimer
$claudeTimer.Interval = [TimeSpan]::FromMilliseconds(500)
$claudeTimer.Add_Tick({
  if (-not $script:claudeAsking) { return }
  if ([ClaudeRunner]::HasResult) {
    $r = [ClaudeRunner]::ConsumeResult()
    if (-not $r) { return }
    $script:claudeAsking = $false
    $AskBtn.IsEnabled = $true
    $AskBtn.Content = '问奕舒'
    if ($script:claudeTimedOut) {
      $script:claudeTimedOut = $false
      Show-ClaudeReply '⚠ 思考超过 150 秒，已经取消啦。可以再问一次试试~'
      return
    }
    $code = [int]$r[0]
    $out = $r[1]
    $err = $r[2]
    $answer = if ($out) { $out.Trim() } else { '' }
    if ($code -eq 0 -and -not [string]::IsNullOrWhiteSpace($answer)) {
      if ($answer.Length -gt 4000) { $answer = $answer.Substring(0, 4000) + '…' }
      Show-ClaudeReply $answer
      $script:talkUntil = (Get-Date).AddSeconds(9)
    } else {
      $lines = @()
      if ($err) { $lines = @($err -split "`r?`n" | Where-Object { $_ -and ($_ -notmatch 'unrecognized_model') }) }
      if ($lines.Count -eq 0 -and $answer) { $lines = @($answer -split "`r?`n") }
      $msg = (@($lines) | Select-Object -First 4) -join "`n"
      if ([string]::IsNullOrWhiteSpace($msg)) { $msg = "调用失败（exit=$code）" }
      Show-ClaudeReply "⚠ $msg"
    }
  } elseif (((Get-Date) - $script:claudeAskStart).TotalSeconds -gt 150) {
    if (-not $script:claudeTimedOut) {
      $script:claudeTimedOut = $true
      [ClaudeRunner]::Cancel()
    }
  }
})

# Show live breathing desktop wallpaper immediately; keep floating card hidden until tray double-click
$wallWin.Show()
Update-Digest
Update-Telemetry
Step-BreathFrame
$breathTimer.Start()
$telemetryTimer.Start()
$claudeTimer.Start()

[void]$app.Run()
