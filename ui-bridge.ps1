# YishuPulse UI Automation bridge: text-only, token-cheap.
# Dot-source this file, then call Get-YishuWindows / Get-YishuUiTree / Invoke-YishuUiClick / Set-YishuUiText.

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes

if (-not ('YishuUiNative' -as [type])) {
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class YishuUiNative {
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern void keybd_event(byte bVk, byte bScan, uint flags, UIntPtr extra);
  public const uint LEFTDOWN = 0x0002;
  public const uint LEFTUP = 0x0004;
  public const byte VK_CONTROL = 0x11;
  public const byte VK_V = 0x56;
  public const uint KEYUP = 0x0002;
  public static void Click(int x, int y) {
    SetCursorPos(x, y);
    System.Threading.Thread.Sleep(80);
    mouse_event(LEFTDOWN, 0, 0, 0, UIntPtr.Zero);
    System.Threading.Thread.Sleep(60);
    mouse_event(LEFTUP, 0, 0, 0, UIntPtr.Zero);
  }
  public static void CtrlV() {
    keybd_event(VK_CONTROL, 0, 0, UIntPtr.Zero);
    keybd_event(VK_V, 0, 0, UIntPtr.Zero);
    System.Threading.Thread.Sleep(60);
    keybd_event(VK_V, 0, KEYUP, UIntPtr.Zero);
    keybd_event(VK_CONTROL, 0, KEYUP, UIntPtr.Zero);
  }
}
"@
}

$script:YishuTrueCondition = [System.Windows.Automation.Condition]::TrueCondition
$script:YishuNodeCount = 0
$script:YishuMaxNodes = 100
$script:YishuMaxDepth = 4

function Get-YishuWindows {
  $root = [System.Windows.Automation.AutomationElement]::RootElement
  $items = @()
  foreach ($el in $root.FindAll([System.Windows.Automation.TreeScope]::Children, $script:YishuTrueCondition)) {
    try {
      $c = $el.Current
      $r = $c.BoundingRectangle
      if ([string]::IsNullOrWhiteSpace($c.Name)) { continue }
      if ($r.Width -le 0 -or $r.Height -le 0) { continue }
      $items += [pscustomobject]@{
        Name = $c.Name
        Class = $c.ClassName
        Pid = $c.ProcessId
        Type = ($c.ControlType.ProgrammaticName -replace '^ControlType\.', '')
        Rect = ('{0},{1} {2}x{3}' -f [int]$r.Left, [int]$r.Top, [int]$r.Width, [int]$r.Height)
      }
    } catch {}
  }
  $items | Format-Table -AutoSize | Out-String -Width 220
}

function Find-YishuWindow([string]$Title) {
  if ([string]::IsNullOrWhiteSpace($Title)) { throw 'WindowTitle is required' }
  $root = [System.Windows.Automation.AutomationElement]::RootElement
  $needle = $Title.ToLowerInvariant()
  $exact = $null
  $partial = $null
  foreach ($el in $root.FindAll([System.Windows.Automation.TreeScope]::Children, $script:YishuTrueCondition)) {
    try {
      $name = [string]$el.Current.Name
      if ([string]::IsNullOrWhiteSpace($name)) { continue }
      $lower = $name.ToLowerInvariant()
      if ($lower -eq $needle) {
        $exact = $el
        break
      }
      if (-not $partial -and $lower.Contains($needle)) { $partial = $el }
    } catch {}
  }
  if ($exact) { return $exact }
  if ($partial) { return $partial }
  return $null
}

function Write-YishuUiNode($Element, [int]$Depth, $Builder) {
  if ($script:YishuNodeCount -ge $script:YishuMaxNodes -or $Depth -gt $script:YishuMaxDepth) { return }
  try {
    $c = $Element.Current
    $type = ($c.ControlType.ProgrammaticName -replace '^ControlType\.', '')
    $name = ([string]$c.Name -replace '\s+', ' ').Trim()
    if ($name.Length -gt 80) { $name = $name.Substring(0, 80) + '...' }
    $id = [string]$c.AutomationId
    $r = $c.BoundingRectangle
    $indent = '  ' * $Depth
    $line = '{0}[{1}] {2}' -f $indent, $type, $name
    if ($id) { $line += ' {id=' + $id + '}' }
    if (-not $c.IsEnabled) { $line += ' (disabled)' }
    if ($r.Width -gt 0) {
      $line += (' ({0},{1},{2},{3})' -f [int]$r.Left, [int]$r.Top, [int]$r.Width, [int]$r.Height)
    }
    [void]$Builder.AppendLine($line)
    $script:YishuNodeCount++
  } catch { return }

  $walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
  $child = $walker.GetFirstChild($Element)
  while ($null -ne $child -and $script:YishuNodeCount -lt $script:YishuMaxNodes) {
    Write-YishuUiNode -Element $child -Depth ($Depth + 1) -Builder $Builder
    $child = $walker.GetNextSibling($child)
  }
}

function Get-YishuUiTree {
  param(
    [string]$WindowTitle,
    [int]$MaxDepth = 4,
    [int]$MaxNodes = 100
  )
  $win = Find-YishuWindow $WindowTitle
  if (-not $win) {
    throw ('window not found: ' + $WindowTitle + '. Run Get-YishuWindows first.')
  }
  $script:YishuNodeCount = 0
  $script:YishuMaxNodes = [Math]::Max(10, [Math]::Min(300, $MaxNodes))
  $script:YishuMaxDepth = [Math]::Max(1, [Math]::Min(8, $MaxDepth))
  $sb = New-Object System.Text.StringBuilder
  $c = $win.Current
  [void]$sb.AppendLine(('window: {0} | Class={1} | PID={2}' -f $c.Name, $c.ClassName, $c.ProcessId))
  Write-YishuUiNode -Element $win -Depth 0 -Builder $sb
  if ($script:YishuNodeCount -ge $script:YishuMaxNodes) {
    [void]$sb.AppendLine('... node limit reached; narrow the window or raise MaxNodes')
  }
  $sb.ToString()
}

function Find-YishuElement($Window, [string]$Name, [string]$ControlType) {
  $all = $Window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $script:YishuTrueCondition)
  $partial = $null
  foreach ($el in $all) {
    try {
      $c = $el.Current
      $type = ($c.ControlType.ProgrammaticName -replace '^ControlType\.', '')
      $typeMatches = $true
      if ($ControlType) {
        $typeMatches = ($type -eq $ControlType -or $type -like ('*' + $ControlType + '*'))
      }
      if (-not $typeMatches) { continue }
      $name = [string]$c.Name
      if ([string]::IsNullOrWhiteSpace($Name)) {
        if ($c.IsEnabled) { return $el }
        continue
      }
      if ($name -eq $Name) { return $el }
      if (-not $partial -and $name -and $name.Contains($Name)) { $partial = $el }
    } catch {}
  }
  return $partial
}

function Invoke-YishuUiClick {
  param(
    [string]$WindowTitle,
    [string]$Name,
    [string]$ControlType = ''
  )
  $win = Find-YishuWindow $WindowTitle
  if (-not $win) { throw ('window not found: ' + $WindowTitle) }
  $el = Find-YishuElement $win $Name $ControlType
  if (-not $el) { throw ('control not found: ' + $Name) }

  try {
    $p = $el.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
    $p.Invoke()
    return ('clicked: ' + $el.Current.Name)
  } catch {}
  try {
    $p = $el.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
    $p.Toggle()
    return ('toggled: ' + $el.Current.Name)
  } catch {}
  try {
    $p = $el.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern)
    $p.Select()
    return ('selected: ' + $el.Current.Name)
  } catch {}

  try { $el.SetFocus() } catch {}
  $r = $el.Current.BoundingRectangle
  if ($r.Width -le 0) { throw ('control does not support click: ' + $Name) }
  try { [YishuUiNative]::SetForegroundWindow([IntPtr]$win.Current.NativeWindowHandle) | Out-Null } catch {}
  [YishuUiNative]::Click([int]($r.Left + $r.Width / 2), [int]($r.Top + $r.Height / 2))
  return ('clicked at rect: ' + $el.Current.Name)
}

function Set-YishuUiText {
  param(
    [string]$WindowTitle,
    [string]$Name,
    [string]$Text,
    [string]$ControlType = 'Edit'
  )
  $win = Find-YishuWindow $WindowTitle
  if (-not $win) { throw ('window not found: ' + $WindowTitle) }
  $el = Find-YishuElement $win $Name $ControlType
  if (-not $el) { throw ('control not found: ' + $Name) }
  try {
    $p = $el.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
    $p.SetValue($Text)
    return ('text set: ' + $el.Current.Name)
  } catch {}

  # Document/rich-edit 控件没有 ValuePattern：聚焦后用剪贴板粘贴，再恢复原剪贴板文本
  $oldClipboard = Get-Clipboard -Raw -ErrorAction SilentlyContinue
  try { [YishuUiNative]::SetForegroundWindow([IntPtr]$win.Current.NativeWindowHandle) | Out-Null } catch {}
  try { $el.SetFocus() } catch {}
  Set-Clipboard -Value $Text
  Start-Sleep -Milliseconds 120
  [YishuUiNative]::CtrlV()
  Start-Sleep -Milliseconds 200
  if ($null -ne $oldClipboard) {
    try { Set-Clipboard -Value $oldClipboard } catch {}
  }
  return ('text pasted: ' + $el.Current.Name)
}

function Focus-YishuWindow {
  param([string]$WindowTitle)
  $win = Find-YishuWindow $WindowTitle
  if (-not $win) { throw ('window not found: ' + $WindowTitle) }
  try { $win.SetFocus() } catch {}
  try { [YishuUiNative]::SetForegroundWindow([IntPtr]$win.Current.NativeWindowHandle) | Out-Null } catch {}
  return ('focused: ' + $win.Current.Name)
}
