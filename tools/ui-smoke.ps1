param(
  [string]$Question = '',
  [int]$TimeoutSec = 120
)

# UI smoke test for YishuPulse: open the card via hotkey, ask Claude, read the reply.
# Pure ASCII on purpose: Windows PowerShell 5.1 reads BOM-less UTF-8 files as GBK.

Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class YishuSmokeNative {
  [DllImport("user32.dll")] public static extern void keybd_event(byte bVk, byte bScan, uint dwFlags, UIntPtr e);
  public static void AltY() {
    keybd_event(0x12, 0, 0, UIntPtr.Zero);
    keybd_event(0x59, 0, 0, UIntPtr.Zero);
    keybd_event(0x59, 0, 2, UIntPtr.Zero);
    keybd_event(0x12, 0, 2, UIntPtr.Zero);
  }
}
"@

function Find-Card {
  $root = [System.Windows.Automation.AutomationElement]::RootElement
  $cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, 'YishuPulse')
  return $root.FindFirst([System.Windows.Automation.TreeScope]::Children, $cond)
}

function Find-ById($Card, [string]$Id) {
  $cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::AutomationIdProperty, $Id)
  return $Card.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $cond)
}

$card = Find-Card
if (-not $card) {
  [YishuSmokeNative]::AltY()
  Start-Sleep -Seconds 2
  $card = Find-Card
}
if (-not $card) { Write-Error 'card window not found'; exit 1 }

if ([string]::IsNullOrWhiteSpace($Question)) {
  # Default question (UTF-8 bytes): "nihao yishu, yong yi ju hua jieshao ni ziji"
  $bytes = [byte[]](0xE4,0xBD,0xA0,0xE5,0xA5,0xBD,0xE5,0xA5,0x95,0xE8,0x88,0x92,0xEF,0xBC,0x8C,0xE7,0x94,0xA8,0xE4,0xB8,0x80,0xE5,0x8F,0xA5,0xE8,0xAF,0x9D,0xE4,0xBB,0x8B,0xE7,0xBB,0x8D,0xE4,0xBD,0xA0,0xE8,0x87,0xAA,0xE5,0xB7,0xB1)
  $Question = [System.Text.Encoding]::UTF8.GetString($bytes)
}

$askBtn = Find-ById $card 'AskBtn'
$edit = Find-ById $card 'ChatBox'
if (-not $askBtn -or -not $edit) { Write-Error 'card controls (AskBtn / ChatBox) not found'; exit 1 }

$idleName = $askBtn.Current.Name
$vp = $edit.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
$vp.SetValue($Question)
Start-Sleep -Milliseconds 300
$askBtn.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
Write-Output ('asked: ' + $Question)

$deadline = (Get-Date).AddSeconds($TimeoutSec)
$reply = $null
$sawBusy = $false
while ((Get-Date) -lt $deadline) {
  Start-Sleep -Milliseconds 600
  $card = Find-Card
  if (-not $card) { continue }
  $askBtn = Find-ById $card 'AskBtn'
  if (-not $askBtn) { continue }
  $name = $askBtn.Current.Name
  if ($name -ne $idleName) { $sawBusy = $true; continue }
  $replyEl = Find-ById $card 'ReplyText'
  if (-not $replyEl) { continue }
  $text = $null
  try { $text = $replyEl.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value } catch {}
  if ($sawBusy -and $text -and $text.Trim()) { $reply = $text.Trim(); break }
}

if (-not $reply) { Write-Error 'timed out waiting for reply'; exit 1 }

Write-Output '--- reply ---'
Write-Output $reply

$card = Find-Card
if ($card) {
  $hide = Find-ById $card 'HideBtn'
  if ($hide) { try { $hide.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke() } catch {} }
}
exit 0
