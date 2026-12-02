# Semantic natural-language app & action matcher for YishuPulse

$script:appsIndexPath = Join-Path $PSScriptRoot 'apps-index.json'
$script:appsUsagePath = Join-Path $PSScriptRoot 'apps-usage.json'
$script:appsCatalog = @()
$script:appsUsage = @{}

$script:semanticProfiles = @(
  @{ Pattern='^antigravity$'; Hint='AI 编程伙伴 · Antigravity'; Tags=@('antigravity','ai编程','智能体','写代码','编程','改bug','开发','对话','找奕舒') },
  @{ Pattern='^cursor$'; Hint='AI 代码编辑器 · Cursor'; Tags=@('cursor','写代码','编程','编辑器','ide','代码','前端','改bug','ai写代码') },
  @{ Pattern='^trae$'; Hint='AI 编辑器 · Trae'; Tags=@('trae','写代码','编程','编辑器','ide') },
  @{ Pattern='^qoder$'; Hint='AI 开发工具 · Qoder'; Tags=@('qoder','写代码','编程','ide') },
  @{ Pattern='^opencode$'; Hint='终端 AI 编程 · OpenCode'; Tags=@('opencode','ai编程','写代码','终端编程') },
  @{ Pattern='hbuilder'; Hint='前端 / UniApp 开发 · HBuilderX'; Tags=@('hbuilder','hbuilderx','uniapp','前端','写页面','小程序','写代码') },
  @{ Pattern='android studio'; Hint='安卓开发 IDE · Android Studio'; Tags=@('android','安卓开发','kotlin','gradle','写app') },
  @{ Pattern='微信开发者工具'; Hint='微信小程序开发与调试'; Tags=@('微信开发者工具','小程序','公众号','前端调试','微信开发') },
  @{ Pattern='^warp$'; Hint='现代 AI 终端命令行'; Tags=@('warp','终端','命令行','shell','powershell','bash','控制台','黑框') },
  @{ Pattern='git bash'; Hint='Git 命令行终端'; Tags=@('git bash','git命令行','bash','命令行') },
  @{ Pattern='^fork$'; Hint='Git 可视化代码管理'; Tags=@('fork','git','代码提交','看diff','分支管理','版本控制') },
  @{ Pattern='github desktop'; Hint='GitHub 桌面客户端'; Tags=@('github','git','代码仓库','拉代码','提交代码') },
  @{ Pattern='gitkraken'; Hint='Git 图形化工具'; Tags=@('gitkraken','git','分支') },
  @{ Pattern='docker desktop'; Hint='容器与镜像管理'; Tags=@('docker','容器','镜像','虚拟化','跑服务') },
  @{ Pattern='cc switch'; Hint='Claude / AI 模型切换工具'; Tags=@('cc switch','ccswitch','claude','切换模型','切换配置','apikey') },
  @{ Pattern='^charles$'; Hint='HTTP/HTTPS 网络抓包调试'; Tags=@('charles','抓包','看接口','网络调试','proxy','http','查请求','青花瓷') },
  @{ Pattern='oss-browser2'; Hint='阿里云 OSS 对象存储管理'; Tags=@('oss','ossbrowser','阿里云','对象存储','上传文件','静态资源','cdn') },
  @{ Pattern='clash verge'; Hint='网络代理 / 科学上网'; Tags=@('clash','翻墙','科学上网','梯子','代理','节点','外网','vpn','出国') },
  @{ Pattern='zoogvpn'; Hint='ZoogVPN 加密隧道'; Tags=@('zoogvpn','vpn','翻墙','科学上网','梯子','外网','节点','加密连网') },
  @{ Pattern='暮光加速'; Hint='暮光网络加速'; Tags=@('暮光','加速','翻墙','梯子','vpn','代理','外网') },
  @{ Pattern='monocloud'; Hint='MonoCloud 网络代理'; Tags=@('monocloud','代理','翻墙','梯子','节点','外网') },
  @{ Pattern='easyconnect'; Hint='深信服企业 VPN 内网接入'; Tags=@('easyconnect','公司vpn','连内网','内网','办公vpn') },
  @{ Pattern='^飞书$'; Hint='飞书沟通、文档与日程'; Tags=@('飞书','feishu','lark','同事','工作群','打卡','审批','日历','开会','看消息') },
  @{ Pattern='企业微信'; Hint='企业微信办公沟通'; Tags=@('企业微信','企微','工作微信','客户群','同事','发消息') },
  @{ Pattern='^微信$'; Hint='微信聊天与文件传输'; Tags=@('微信','wechat','wx','聊天','发消息','朋友圈','找人','传文件') },
  @{ Pattern='腾讯会议'; Hint='线上语音视频会议'; Tags=@('腾讯会议','wemeet','开会','会议','线上会议','视频会议','入会','分享屏幕') },
  @{ Pattern='zoom workplace'; Hint='Zoom 国际视频会议'; Tags=@('zoom','开会','国际会议','英文会议','视频会议') },
  @{ Pattern='discord'; Hint='Discord 语音与社区频道'; Tags=@('discord','语音频道','社区','开黑','外网聊天') },
  @{ Pattern='telegram'; Hint='Telegram 即时通讯'; Tags=@('telegram','tg','电报','纸飞机','频道') },
  @{ Pattern='todesk'; Hint='ToDesk 远程桌面控制'; Tags=@('todesk','远程','远程桌面','远程控制','远控','连电脑','远程协助','帮修电脑') },
  @{ Pattern='向日葵远程控制'; Hint='向日葵远程协助'; Tags=@('向日葵','远程','远程控制','远控','远程协助','连家里电脑') },
  @{ Pattern='无界趣连'; Hint='手机电脑互联远程控制'; Tags=@('无界趣连','远程','投屏','控制手机','连手机') },
  @{ Pattern='手机助理'; Hint='荣耀手机连接与传文件'; Tags=@('手机助理','荣耀','连手机','传文件','备份手机','手机导出') },
  @{ Pattern='^obsidian$'; Hint='Markdown 双链笔记与知识库'; Tags=@('obsidian','笔记','知识库','markdown','记灵感','写笔记','双链','日记') },
  @{ Pattern='^figma$'; Hint='UI 原型与设计稿查看'; Tags=@('figma','设计稿','原型','ui','切图','看图','设计') },
  @{ Pattern='inkscape'; Hint='SVG 矢量绘图工具'; Tags=@('inkscape','svg','矢量图','画图','图标编辑','抠图') },
  @{ Pattern='wps office'; Hint='Word / Excel / PPT / PDF 办公'; Tags=@('wps','word','excel','ppt','表格','文档','写报告','看pdf','幻灯片','办公') },
  @{ Pattern='wps图片'; Hint='快速看图与图片轻修'; Tags=@('wps图片','看图','看图片','浏览照片','图片查看') },
  @{ Pattern='^pixpin$'; Hint='截图、贴图、OCR 与录屏'; Tags=@('pixpin','截图','截屏','贴图','长截图','取色','文字识别','ocr','录屏') },
  @{ Pattern='vlc media player'; Hint='全能视频音频播放器'; Tags=@('vlc','看视频','放电影','播放器','看片','播音频','mp4','mov') },
  @{ Pattern='剪映'; Hint='视频剪辑与字幕制作'; Tags=@('剪映','剪视频','剪辑','做视频','加字幕','导出视频') },
  @{ Pattern='logi options\+'; Hint='罗技鼠标键盘按键与流转设置'; Tags=@('logi','options','罗技','鼠标','键盘','按键映射','调dpi','外设') },
  @{ Pattern='logi tune'; Hint='罗技耳机摄像头调节'; Tags=@('logi tune','罗技耳机','摄像头','麦克风') },
  @{ Pattern='雷电模拟器14'; Hint='安卓模拟器运行手游/App'; Tags=@('雷电','模拟器','安卓模拟器','跑apk','手机应用') },
  @{ Pattern='雷电多开器'; Hint='多开安卓模拟器实例'; Tags=@('雷电多开','多开','多开模拟器') },
  @{ Pattern='google chrome'; Hint='Google Chrome 主浏览器'; Tags=@('chrome','谷歌浏览器','浏览器','上网','开网页','看网站','查资料') },
  @{ Pattern='林雄 - chrome'; Hint='Chrome · 林雄个人配置文件'; Tags=@('林雄','个人浏览器','chrome林雄') },
  @{ Pattern='谷歌专用浏览器'; Hint='Chrome · 专用浏览器配置'; Tags=@('谷歌专用','专用浏览器','谷歌') },
  @{ Pattern='microsoft edge'; Hint='Microsoft Edge 浏览器'; Tags=@('edge','微软浏览器','浏览器','开网页') },
  @{ Pattern='展厅管理后台'; Hint='本地展厅管理后台网页 (localhost)'; Tags=@('展厅','展厅管理','管理后台','后台网页','localhost') },
  @{ Pattern='zip0\.com'; Hint='ZIP0.COM 网页应用'; Tags=@('zip0','zip0.com','解压网页') },
  @{ Pattern='有灵屏型智能体'; Hint='有灵屏型智能体桌面端'; Tags=@('有灵','屏型智能体','智能体') },
  @{ Pattern='^aya$'; Hint='AYA 桌面应用'; Tags=@('aya') },
  @{ Pattern='fhmaster'; Hint='FHMaster 设备/服务工具'; Tags=@('fhmaster') },
  @{ Pattern='7-zip'; Hint='7-Zip 压缩与解压管理器'; Tags=@('7z','7zip','压缩','解压','打包') }
)

$script:builtinItems = @(
  [PSCustomObject]@{ Id='act-metabolize'; Name='立即新陈代谢'; Hint='清理临时缓存并归档下载目录'; Type='action'; Action='metabolize'; Scope='builtin'; Tags=@('立即代谢','新陈代谢','清理电脑','清理垃圾','瘦身','清缓存','腾空间','吐纳') },
  [PSCustomObject]@{ Id='act-archive'; Name='打开下载归档'; Hint='打开 Downloads\_归档 文件夹'; Type='action'; Action='archive'; Scope='builtin'; Tags=@('下载归档','找下载','看归档','下载文件','downloads') },
  [PSCustomObject]@{ Id='act-log'; Name='查看代谢早报日志'; Hint='用记事本打开 metabolize.log'; Type='action'; Action='log'; Scope='builtin'; Tags=@('早报','日志','代谢记录','看日志','总结') },
  [PSCustomObject]@{ Id='act-restore-icons'; Name='恢复桌面快捷方式'; Hint='把之前收起的快捷方式放回桌面'; Type='action'; Action='restore-shortcuts'; Scope='builtin'; Tags=@('恢复快捷方式','还原桌面图标','放回快捷方式','把快捷方式恢复') },
  [PSCustomObject]@{ Id='sys-calc'; Name='计算器'; Hint='Windows 系统计算器'; Type='app'; LaunchPath='calc.exe'; TargetPath='calc.exe'; Arguments=''; WorkDir=''; Scope='builtin'; Tags=@('计算器','算账','算一下','calc') },
  [PSCustomObject]@{ Id='sys-notepad'; Name='记事本'; Hint='快速草稿与纯文本编辑'; Type='app'; LaunchPath='notepad.exe'; TargetPath='notepad.exe'; Arguments=''; WorkDir=''; Scope='builtin'; Tags=@('记事本','写草稿','文本','notepad') },
  [PSCustomObject]@{ Id='sys-settings'; Name='Windows 系统设置'; Hint='网络、显示、蓝牙与系统设置'; Type='app'; LaunchPath='ms-settings:'; TargetPath='ms-settings:'; Arguments=''; WorkDir=''; Scope='builtin'; Tags=@('系统设置','设置','连wifi','蓝牙','改分辨率','windows设置') },
  [PSCustomObject]@{ Id='sys-explorer'; Name='文件资源管理器'; Hint='打开此电脑与磁盘目录'; Type='app'; LaunchPath='explorer.exe'; TargetPath='explorer.exe'; Arguments=''; WorkDir=''; Scope='builtin'; Tags=@('此电脑','我的电脑','资源管理器','看盘','打开文件','c盘','d盘') },
  [PSCustomObject]@{ Id='sys-taskmgr'; Name='任务管理器'; Hint='查看进程与系统资源占用'; Type='app'; LaunchPath='taskmgr.exe'; TargetPath='taskmgr.exe'; Arguments=''; WorkDir=''; Scope='builtin'; Tags=@('任务管理器','看进程','电脑卡','杀进程','taskmgr') }
)

function Initialize-SemanticCatalog {
  $script:appsUsage = @{}
  if (Test-Path $script:appsUsagePath) {
    try {
      $uObj = Get-Content $script:appsUsagePath -Raw -Encoding UTF8 | ConvertFrom-Json
      if ($uObj) {
        foreach ($prop in $uObj.PSObject.Properties) {
          $script:appsUsage[$prop.Name] = [int]$prop.Value
        }
      }
    } catch {}
  }

  $loaded = @()
  if (Test-Path $script:appsIndexPath) {
    try {
      $rawJson = Get-Content $script:appsIndexPath -Raw -Encoding UTF8 | ConvertFrom-Json
      if ($rawJson) { $loaded = @($rawJson) }
    } catch {}
  }

  $catalog = New-Object System.Collections.Generic.List[object]
  foreach ($b in $script:builtinItems) {
    $catalog.Add($b)
  }

  foreach ($item in $loaded) {
    $nameLower = ([string]$item.Name).ToLowerInvariant()
    $hint = if ($item.Scope -in 'user','public') { '桌面应用快捷方式' } else { '开始菜单应用' }
    $tags = New-Object System.Collections.Generic.List[string]
    $tags.Add($nameLower)
    # Split camel/space/hyphen words into searchable tokens
    foreach ($tok in ($nameLower -split '[\s\-_\.]+')) {
      if ($tok.Length -ge 2) { $tags.Add($tok) }
    }

    foreach ($prof in $script:semanticProfiles) {
      if ($nameLower -match $prof.Pattern) {
        $hint = $prof.Hint
        foreach ($tg in $prof.Tags) { $tags.Add($tg.ToLowerInvariant()) }
        break
      }
    }

    $catalog.Add([PSCustomObject]@{
      Id         = [string]$item.Id
      Name       = [string]$item.Name
      Hint       = $hint
      Type       = 'app'
      Action     = ''
      LaunchPath = [string]$item.LaunchPath
      TargetPath = [string]$item.TargetPath
      Arguments  = [string]$item.Arguments
      WorkDir    = [string]$item.WorkDir
      Scope      = [string]$item.Scope
      Tags       = @($tags | Select-Object -Unique)
    })
  }
  $script:appsCatalog = $catalog.ToArray()
}

function Test-IsChatQuery([string]$RawText) {
  $t = $RawText.Trim()
  if ([string]::IsNullOrWhiteSpace($t)) { return $true }
  if ($t -match '[?？]$') { return $true }
  if ($t -match '^(问奕舒|奕舒|请问|解释|为什么|为啥|怎么会|怎么办|如何|什么是|帮我写|帮我分析|帮我总结|帮我查|推荐)') { return $true }
  if ($t -match '(为什么|怎么这么|卡不卡|占用多少|怎么解决|好不好用|卸掉|删除)' -and $t -notmatch '^(打开|启动|开一下|开启|运行|去|用)') { return $true }
  return $false
}

function Find-SemanticMatches([string]$RawText, [int]$Limit = 3) {
  $text = $RawText.Trim()
  if ([string]::IsNullOrWhiteSpace($text)) { return @() }

  $lower = $text.ToLowerInvariant()
  # Extract core semantic intent by removing polite/launch filler words
  $core = $lower -replace '^(帮我|请帮我|麻烦|我想|我要|给我|能|可以)?\s*(打开|启动|开一下|开启|运行|进入|切换|使用|用一下|看看|找一下)?\s*', ''
  $core = $core -replace '(一下|一个|这个|那个|软件|应用|程序|工具|吧|呀|啊|呢|的)$', ''
  $core = $core.Trim()
  if ([string]::IsNullOrWhiteSpace($core)) { $core = $lower }

  # Build 2-char CJK n-grams + alphanumeric tokens from $core for fuzzy semantic matching
  $ngrams = New-Object System.Collections.Generic.List[string]
  foreach ($w in ($core -split '[\s,，。！!]+')) {
    if ($w.Length -ge 2) { $ngrams.Add($w) }
    if ($w -match '[\u4e00-\u9fa5]' -and $w.Length -ge 2) {
      for ($i = 0; $i -le $w.Length - 2; $i++) {
        $ngrams.Add($w.Substring($i, 2))
      }
    }
  }
  $uniqueNgrams = @($ngrams | Select-Object -Unique)

  $scored = @()
  foreach ($entry in $script:appsCatalog) {
    $score = 0
    $nameL = $entry.Name.ToLowerInvariant()

    if ($core -eq $nameL -or $lower -eq $nameL) {
      $score += 50
    } elseif ($nameL.StartsWith($core)) {
      $score += 32
    } elseif ($nameL.Contains($core) -and $core.Length -ge 2) {
      $score += 24
    } elseif ($core.Contains($nameL) -and $nameL.Length -ge 2) {
      $score += 22
    }

    foreach ($tg in $entry.Tags) {
      if ($tg.Length -lt 2) { continue }
      if ($core -eq $tg) {
        $score += 34
      } elseif ($core.Contains($tg) -or $lower.Contains($tg)) {
        $score += 18 + [math]::Min(10, $tg.Length * 2)
      } elseif ($tg.Contains($core) -and $core.Length -ge 2) {
        $score += 14 + [math]::Min(6, $core.Length * 2)
      }
    }

    # N-gram semantic overlap bonus (helps catch natural phrasing like "开视频会议", "做矢量图标", "抓个包")
    if ($uniqueNgrams.Count -gt 0) {
      $hitCount = 0
      foreach ($ng in $uniqueNgrams) {
        $matchedNg = $false
        if ($nameL.Contains($ng)) { $matchedNg = $true }
        else {
          foreach ($tg in $entry.Tags) {
            if ($tg.Contains($ng)) { $matchedNg = $true; break }
          }
        }
        if ($matchedNg) { $hitCount++ }
      }
      if ($hitCount -gt 0) {
        $score += [math]::Min(24, $hitCount * 6)
      }
    }

    if ($score -le 0) { continue }

    if ($entry.Scope -in 'user', 'public', 'builtin') { $score += 4 }
    if ($script:appsUsage.ContainsKey($entry.Id)) {
      $score += [math]::Min(12, $script:appsUsage[$entry.Id] * 2)
    }

    if ($score -ge 12) {
      $scored += [PSCustomObject]@{ Entry = $entry; Score = $score }
    }
  }

  return @($scored | Sort-Object Score -Descending | Select-Object -First $Limit | ForEach-Object { $_.Entry })
}

function Record-AppUsage([string]$AppId) {
  if ([string]::IsNullOrWhiteSpace($AppId)) { return }
  if ($script:appsUsage.ContainsKey($AppId)) {
    $script:appsUsage[$AppId] = [int]$script:appsUsage[$AppId] + 1
  } else {
    $script:appsUsage[$AppId] = 1
  }
  try {
    $json = $script:appsUsage | ConvertTo-Json -Depth 2
    [System.IO.File]::WriteAllText($script:appsUsagePath, $json, [System.Text.UTF8Encoding]::new($true))
  } catch {}
}

function Restore-DesktopShortcuts {
  $backupUser = Join-Path $PSScriptRoot 'shortcuts-backup\User'
  $backupPublic = Join-Path $PSScriptRoot 'shortcuts-backup\Public'
  $restored = 0
  if (Test-Path $backupUser) {
    Get-ChildItem $backupUser -Force -ErrorAction SilentlyContinue | ForEach-Object {
      Move-Item -LiteralPath $_.FullName -Destination (Join-Path 'C:\Users\Administrator\Desktop' $_.Name) -Force -ErrorAction SilentlyContinue
      $restored++
    }
  }
  if (Test-Path $backupPublic) {
    Get-ChildItem $backupPublic -Force -ErrorAction SilentlyContinue | ForEach-Object {
      Move-Item -LiteralPath $_.FullName -Destination (Join-Path 'C:\Users\Public\Desktop' $_.Name) -Force -ErrorAction SilentlyContinue
      $restored++
    }
  }
  [NativeHelper]::SHChangeNotify(0x08000000, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero)
  return $restored
}
