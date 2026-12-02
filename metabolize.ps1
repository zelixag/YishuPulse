param(
  [switch]$Clean,
  [switch]$Report,
  [switch]$Notify,
  [int]$ArchiveAgeHours = 24
)

$ErrorActionPreference = 'SilentlyContinue'
$rootDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$logFile = Join-Path $rootDir 'logs\metabolize.log'

function Get-DirBytes([string]$Path) {
  if (-not (Test-Path $Path)) { return 0L }
  $sum = (Get-ChildItem -Path $Path -Recurse -File -Force -ErrorAction SilentlyContinue | Measure-Object -Property Length -Sum).Sum
  if ($null -eq $sum) { return 0L }
  return [int64]$sum
}

function Clear-OldTemp([string]$Path, [datetime]$Cutoff) {
  if (-not (Test-Path $Path)) { return 0L }
  $freed = 0L
  Get-ChildItem -Path $Path -Recurse -File -Force -ErrorAction SilentlyContinue |
    Where-Object { $_.LastWriteTime -lt $Cutoff } |
    ForEach-Object {
      $len = $_.Length
      Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue
      if (-not (Test-Path -LiteralPath $_.FullName)) {
        $freed += $len
      }
    }
  Get-ChildItem -Path $Path -Recurse -Directory -Force -ErrorAction SilentlyContinue |
    Sort-Object { $_.FullName.Length } -Descending |
    ForEach-Object {
      if ($_.LastWriteTime -lt $Cutoff -and @(Get-ChildItem -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue).Count -eq 0) {
        Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue
      }
    }
  return $freed
}

function Show-MetabolismToast([string]$Title, [string]$Body) {
  try {
    [Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
    [Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null
    $safeTitle = [System.Security.SecurityElement]::Escape($Title)
    $safeBody = [System.Security.SecurityElement]::Escape($Body)
    $xml = "<toast><visual><binding template='ToastGeneric'><text>$safeTitle</text><text>$safeBody</text></binding></visual></toast>"
    $doc = New-Object Windows.Data.Xml.Dom.XmlDocument
    $doc.LoadXml($xml)
    $toast = New-Object Windows.UI.Notifications.ToastNotification $doc
    [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('Windows PowerShell').Show($toast)
  } catch {
    # Fallback silent if toast subsystem unavailable in background session
  }
}

$stats = [ordered]@{
  Timestamp       = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss')
  TempFreedMB     = 0.0
  PackageFreedMB  = 0.0
  ArchivedFiles   = 0
  ArchivedMB      = 0.0
}

if ($Clean) {
  $cutoff = (Get-Date).AddHours(-24)
  $tempBytes = 0L
  $tempBytes += Clear-OldTemp $env:TEMP $cutoff
  $tempBytes += Clear-OldTemp 'C:\Windows\Temp' $cutoff
  $tempBytes += Clear-OldTemp (Join-Path $env:LOCALAPPDATA 'CrashDumps') $cutoff
  $stats.TempFreedMB = [math]::Round($tempBytes / 1MB, 1)

  $pkgBefore = (Get-DirBytes (Join-Path $env:LOCALAPPDATA 'npm-cache')) + (Get-DirBytes (Join-Path $env:LOCALAPPDATA 'pnpm\store'))
  $npmCmd = Get-Command npm.cmd -ErrorAction SilentlyContinue
  if ($npmCmd) {
    & $npmCmd.Source cache clean --force *> $null
  }
  $pnpmCmd = Get-Command pnpm.cmd -ErrorAction SilentlyContinue
  if ($pnpmCmd) {
    & $pnpmCmd.Source store prune *> $null
  }
  $pkgAfter = (Get-DirBytes (Join-Path $env:LOCALAPPDATA 'npm-cache')) + (Get-DirBytes (Join-Path $env:LOCALAPPDATA 'pnpm\store'))
  $stats.PackageFreedMB = [math]::Round([math]::Max(0, $pkgBefore - $pkgAfter) / 1MB, 1)

  $downloads = Join-Path $env:USERPROFILE 'Downloads'
  $archiveRoot = Join-Path $downloads '_归档'
  $archiveCutoff = (Get-Date).AddHours(-$ArchiveAgeHours)
  $categoryMap = @{
    '.exe' = '安装包'; '.msi' = '安装包'; '.msix' = '安装包'; '.bat' = '安装包'; '.ps1' = '安装包'
    '.doc' = '文档'; '.docx' = '文档'; '.pdf' = '文档'; '.xls' = '文档'; '.xlsx' = '文档'; '.ppt' = '文档'; '.pptx' = '文档'; '.md' = '文档'; '.txt' = '文档'; '.csv' = '文档'; '.json' = '文档'; '.html' = '文档'
    '.jpg' = '图片'; '.jpeg' = '图片'; '.png' = '图片'; '.webp' = '图片'; '.gif' = '图片'; '.svg' = '图片'; '.ico' = '图片'
    '.zip' = '压缩包'; '.7z' = '压缩包'; '.rar' = '压缩包'; '.tar' = '压缩包'; '.gz' = '压缩包'
    '.mp4' = '音视频'; '.mov' = '音视频'; '.mkv' = '音视频'; '.webm' = '音视频'; '.mp3' = '音视频'; '.wav' = '音视频'
  }
  $skipExts = @('.crdownload', '.part', '.tmp', '.download')

  $archivedBytes = 0L
  Get-ChildItem -Path $downloads -File -Force -ErrorAction SilentlyContinue |
    Where-Object { $_.LastWriteTime -lt $archiveCutoff -and ($skipExts -notcontains $_.Extension.ToLowerInvariant()) } |
    ForEach-Object {
      $ext = $_.Extension.ToLowerInvariant()
      $bucket = if ($categoryMap.ContainsKey($ext)) { $categoryMap[$ext] } else { '其他' }
      $destDir = Join-Path $archiveRoot $bucket
      if (-not (Test-Path $destDir)) {
        New-Item -ItemType Directory -Force -Path $destDir | Out-Null
      }
      $destPath = Join-Path $destDir $_.Name
      if (Test-Path -LiteralPath $destPath) {
        $stamp = Get-Date -Format 'yyyyMMdd_HHmmss'
        $destPath = Join-Path $destDir ("{0}_{1}{2}" -f $_.BaseName, $stamp, $_.Extension)
      }
      $len = $_.Length
      Move-Item -LiteralPath $_.FullName -Destination $destPath -ErrorAction SilentlyContinue
      if (Test-Path -LiteralPath $destPath) {
        $stats.ArchivedFiles += 1
        $archivedBytes += $len
      }
    }
  $stats.ArchivedMB = [math]::Round($archivedBytes / 1MB, 1)

  if ((Test-Path $logFile) -and (Get-Item $logFile).Length -gt 1MB) {
    Move-Item -Path $logFile -Destination "$logFile.bak" -Force
  }
  $line = "{0} | temp={1}MB | pkg={2}MB | archived={3} files ({4}MB)" -f $stats.Timestamp, $stats.TempFreedMB, $stats.PackageFreedMB, $stats.ArchivedFiles, $stats.ArchivedMB
  Add-Content -Path $logFile -Value $line -Encoding UTF8

  if ($Notify) {
    $totalMB = [math]::Round($stats.TempFreedMB + $stats.PackageFreedMB, 1)
    $cFreeGB = [math]::Round(([System.IO.DriveInfo]::new('C').AvailableFreeSpace / 1GB), 1)
    $msg = "释放缓存 {0} MB，归档下载 {1} 项；C盘余 {2} GB" -f $totalMB, $stats.ArchivedFiles, $cFreeGB
    Show-MetabolismToast 'YishuPulse · 新陈代谢完成' $msg
  }
}

if ($Report -or (-not $Clean)) {
  Write-Output "=== METABOLISM SUMMARY ==="
  $stats.GetEnumerator() | ForEach-Object { "{0}: {1}" -f $_.Key, $_.Value }

  Write-Output "=== DRIVES ==="
  Get-PSDrive -PSProvider FileSystem |
    Select-Object Name, @{N='UsedGB';E={[math]::Round($_.Used/1GB,2)}}, @{N='FreeGB';E={[math]::Round($_.Free/1GB,2)}} |
    Format-Table -AutoSize | Out-String

  Write-Output "=== RECENT USER APPS (PREFETCH TOP 12) ==="
  $noise = '^(SVCHOST|CMD|CONHOST|DLLHOST|RUNTIMEBROKER|SEARCH|TASKHOSTW|BACKGROUNDTASKHOST|WMIPRVSE|AUDIODG|DOSKEY|REG|FIND|SORT|CUT|HEAD|TAIL|CAT|LS|MV|RM|SLEEP|UNAME|DIRNAME|BASENAME|CYGPATH|TIWORKER|TRUSTEDINSTALLER|SPPSVC|SMARTSCREEN|CHXSMARTSCREEN|WERFAULT|LOGONUI|OPENWITH|UPDAT)'
  Get-ChildItem 'C:\Windows\Prefetch\*.pf' -ErrorAction SilentlyContinue |
    Group-Object { ($_.Name -split '-')[0] } |
    ForEach-Object {
      $latest = $_.Group | Sort-Object LastWriteTime -Descending | Select-Object -First 1
      [PSCustomObject]@{ Exe = $_.Name; LastRun = $latest.LastWriteTime }
    } |
    Where-Object { $_.Exe -notmatch $noise } |
    Sort-Object LastRun -Descending |
    Select-Object -First 12 |
    Format-Table -AutoSize | Out-String

  Write-Output "=== SCHEDULED TASKS HEALTH ==="
  @('BaiduPush', 'OpenClaw Gateway', 'cc-connect') | ForEach-Object {
    $t = Get-ScheduledTask -TaskName $_ -ErrorAction SilentlyContinue
    if ($t) {
      $info = $t | Get-ScheduledTaskInfo
      "{0} | State={1} | LastRun={2:yyyy-MM-dd HH:mm} | LastResult={3}" -f $t.TaskName, $t.State, $info.LastRunTime, $info.LastTaskResult
    }
  }
}