//! 语义启动器：从旧版 `semantic-launcher.ps1` 逐行移植。
//! 负责加载 apps-index.json、应用画像、2-gram 模糊评分、用量加权与启动。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};

use crate::{conversation, logging, paths, state, system, win32};

// ---------- 数据 ----------

#[derive(serde::Deserialize, Debug, Clone, Default)]
struct IndexEntry {
    #[serde(rename = "Id", default)]
    id: String,
    #[serde(rename = "Name", default)]
    name: String,
    #[serde(rename = "Scope", default)]
    scope: String,
    #[serde(rename = "LaunchPath", default)]
    launch_path: String,
    #[serde(rename = "TargetPath", default)]
    target_path: String,
    #[serde(rename = "Arguments", default)]
    arguments: String,
    #[serde(rename = "WorkDir", default)]
    work_dir: String,
}

#[derive(Clone, Debug)]
enum EntryKind {
    App,
    Action(&'static str),
}

#[derive(Clone, Debug)]
struct CatalogEntry {
    id: String,
    name: String,
    hint: String,
    kind: EntryKind,
    launch_path: String,
    target_path: String,
    arguments: String,
    work_dir: String,
    scope: String,
    tags: Vec<String>,
}

struct Profile {
    pattern: &'static str,
    hint: &'static str,
    tags: &'static [&'static str],
}

const PROFILES: &[Profile] = &[
    Profile { pattern: "^antigravity$", hint: "AI 编程伙伴 · Antigravity", tags: &["antigravity","ai编程","智能体","写代码","编程","改bug","开发","对话","找奕舒"] },
    Profile { pattern: "^cursor$", hint: "AI 代码编辑器 · Cursor", tags: &["cursor","写代码","编程","编辑器","ide","代码","前端","改bug","ai写代码"] },
    Profile { pattern: "^trae$", hint: "AI 编辑器 · Trae", tags: &["trae","写代码","编程","编辑器","ide"] },
    Profile { pattern: "^qoder$", hint: "AI 开发工具 · Qoder", tags: &["qoder","写代码","编程","ide"] },
    Profile { pattern: "^opencode$", hint: "终端 AI 编程 · OpenCode", tags: &["opencode","ai编程","写代码","终端编程"] },
    Profile { pattern: "hbuilder", hint: "前端 / UniApp 开发 · HBuilderX", tags: &["hbuilder","hbuilderx","uniapp","前端","写页面","小程序","写代码"] },
    Profile { pattern: "android studio", hint: "安卓开发 IDE · Android Studio", tags: &["android","安卓开发","kotlin","gradle","写app"] },
    Profile { pattern: "微信开发者工具", hint: "微信小程序开发与调试", tags: &["微信开发者工具","小程序","公众号","前端调试","微信开发"] },
    Profile { pattern: "^warp$", hint: "现代 AI 终端命令行", tags: &["warp","终端","命令行","shell","powershell","bash","控制台","黑框"] },
    Profile { pattern: "git bash", hint: "Git 命令行终端", tags: &["git bash","git命令行","bash","命令行"] },
    Profile { pattern: "^fork$", hint: "Git 可视化代码管理", tags: &["fork","git","代码提交","看diff","分支管理","版本控制"] },
    Profile { pattern: "github desktop", hint: "GitHub 桌面客户端", tags: &["github","git","代码仓库","拉代码","提交代码"] },
    Profile { pattern: "gitkraken", hint: "Git 图形化工具", tags: &["gitkraken","git","分支"] },
    Profile { pattern: "docker desktop", hint: "容器与镜像管理", tags: &["docker","容器","镜像","虚拟化","跑服务"] },
    Profile { pattern: "cc switch", hint: "Claude / AI 模型切换工具", tags: &["cc switch","ccswitch","claude","切换模型","切换配置","apikey"] },
    Profile { pattern: "^charles$", hint: "HTTP/HTTPS 网络抓包调试", tags: &["charles","抓包","看接口","网络调试","proxy","http","查请求","青花瓷"] },
    Profile { pattern: "oss-browser2", hint: "阿里云 OSS 对象存储管理", tags: &["oss","ossbrowser","阿里云","对象存储","上传文件","静态资源","cdn"] },
    Profile { pattern: "clash verge", hint: "网络代理 / 科学上网", tags: &["clash","翻墙","科学上网","梯子","代理","节点","外网","vpn","出国"] },
    Profile { pattern: "zoogvpn", hint: "ZoogVPN 加密隧道", tags: &["zoogvpn","vpn","翻墙","科学上网","梯子","外网","节点","加密连网"] },
    Profile { pattern: "暮光加速", hint: "暮光网络加速", tags: &["暮光","加速","翻墙","梯子","vpn","代理","外网"] },
    Profile { pattern: "monocloud", hint: "MonoCloud 网络代理", tags: &["monocloud","代理","翻墙","梯子","节点","外网"] },
    Profile { pattern: "easyconnect", hint: "深信服企业 VPN 内网接入", tags: &["easyconnect","公司vpn","连内网","内网","办公vpn"] },
    Profile { pattern: "^飞书$", hint: "飞书沟通、文档与日程", tags: &["飞书","feishu","lark","同事","工作群","打卡","审批","日历","开会","看消息"] },
    Profile { pattern: "企业微信", hint: "企业微信办公沟通", tags: &["企业微信","企微","工作微信","客户群","同事","发消息"] },
    Profile { pattern: "^微信$", hint: "微信聊天与文件传输", tags: &["微信","wechat","wx","聊天","发消息","朋友圈","找人","传文件"] },
    Profile { pattern: "腾讯会议", hint: "线上语音视频会议", tags: &["腾讯会议","wemeet","开会","会议","线上会议","视频会议","入会","分享屏幕"] },
    Profile { pattern: "zoom workplace", hint: "Zoom 国际视频会议", tags: &["zoom","开会","国际会议","英文会议","视频会议"] },
    Profile { pattern: "discord", hint: "Discord 语音与社区频道", tags: &["discord","语音频道","社区","开黑","外网聊天"] },
    Profile { pattern: "telegram", hint: "Telegram 即时通讯", tags: &["telegram","tg","电报","纸飞机","频道"] },
    Profile { pattern: "todesk", hint: "ToDesk 远程桌面控制", tags: &["todesk","远程","远程桌面","远程控制","远控","连电脑","远程协助","帮修电脑"] },
    Profile { pattern: "向日葵远程控制", hint: "向日葵远程协助", tags: &["向日葵","远程","远程控制","远控","远程协助","连家里电脑"] },
    Profile { pattern: "无界趣连", hint: "手机电脑互联远程控制", tags: &["无界趣连","远程","投屏","控制手机","连手机"] },
    Profile { pattern: "手机助理", hint: "荣耀手机连接与传文件", tags: &["手机助理","荣耀","连手机","传文件","备份手机","手机导出"] },
    Profile { pattern: "^obsidian$", hint: "Markdown 双链笔记与知识库", tags: &["obsidian","笔记","知识库","markdown","记灵感","写笔记","双链","日记"] },
    Profile { pattern: "^figma$", hint: "UI 原型与设计稿查看", tags: &["figma","设计稿","原型","ui","切图","看图","设计"] },
    Profile { pattern: "inkscape", hint: "SVG 矢量绘图工具", tags: &["inkscape","svg","矢量图","画图","图标编辑","抠图"] },
    Profile { pattern: "wps office", hint: "Word / Excel / PPT / PDF 办公", tags: &["wps","word","excel","ppt","表格","文档","写报告","看pdf","幻灯片","办公"] },
    Profile { pattern: "wps图片", hint: "快速看图与图片轻修", tags: &["wps图片","看图","看图片","浏览照片","图片查看"] },
    Profile { pattern: "^pixpin$", hint: "截图、贴图、OCR 与录屏", tags: &["pixpin","截图","截屏","贴图","长截图","取色","文字识别","ocr","录屏"] },
    Profile { pattern: "vlc media player", hint: "全能视频音频播放器", tags: &["vlc","看视频","放电影","播放器","看片","播音频","mp4","mov"] },
    Profile { pattern: "剪映", hint: "视频剪辑与字幕制作", tags: &["剪映","剪视频","剪辑","做视频","加字幕","导出视频"] },
    Profile { pattern: "logi options\\+", hint: "罗技鼠标键盘按键与流转设置", tags: &["logi","options","罗技","鼠标","键盘","按键映射","调dpi","外设"] },
    Profile { pattern: "logi tune", hint: "罗技耳机摄像头调节", tags: &["logi tune","罗技耳机","摄像头","麦克风"] },
    Profile { pattern: "雷电模拟器14", hint: "安卓模拟器运行手游/App", tags: &["雷电","模拟器","安卓模拟器","跑apk","手机应用"] },
    Profile { pattern: "雷电多开器", hint: "多开安卓模拟器实例", tags: &["雷电多开","多开","多开模拟器"] },
    Profile { pattern: "google chrome", hint: "Google Chrome 主浏览器", tags: &["chrome","谷歌浏览器","浏览器","上网","开网页","看网站","查资料"] },
    Profile { pattern: "林雄 - chrome", hint: "Chrome · 林雄个人配置文件", tags: &["林雄","个人浏览器","chrome林雄"] },
    Profile { pattern: "谷歌专用浏览器", hint: "Chrome · 专用浏览器配置", tags: &["谷歌专用","专用浏览器","谷歌"] },
    Profile { pattern: "microsoft edge", hint: "Microsoft Edge 浏览器", tags: &["edge","微软浏览器","浏览器","开网页"] },
    Profile { pattern: "展厅管理后台", hint: "本地展厅管理后台网页 (localhost)", tags: &["展厅","展厅管理","管理后台","后台网页","localhost"] },
    Profile { pattern: "zip0\\.com", hint: "ZIP0.COM 网页应用", tags: &["zip0","zip0.com","解压网页"] },
    Profile { pattern: "有灵屏型智能体", hint: "有灵屏型智能体桌面端", tags: &["有灵","屏型智能体","智能体"] },
    Profile { pattern: "^aya$", hint: "AYA 桌面应用", tags: &["aya"] },
    Profile { pattern: "fhmaster", hint: "FHMaster 设备/服务工具", tags: &["fhmaster"] },
    Profile { pattern: "7-zip", hint: "7-Zip 压缩与解压管理器", tags: &["7z","7zip","压缩","解压","打包"] },
];

fn builtin(
    id: &str,
    name: &str,
    hint: &str,
    kind: EntryKind,
    launch_path: &str,
    tags: &[&str],
) -> CatalogEntry {
    CatalogEntry {
        id: id.to_string(),
        name: name.to_string(),
        hint: hint.to_string(),
        kind,
        launch_path: launch_path.to_string(),
        target_path: launch_path.to_string(),
        arguments: String::new(),
        work_dir: String::new(),
        scope: "builtin".to_string(),
        tags: tags.iter().map(|t| t.to_lowercase()).collect(),
    }
}

fn builtin_entries() -> Vec<CatalogEntry> {
    vec![
        builtin("act-metabolize", "立即新陈代谢", "清理临时缓存并归档下载目录", EntryKind::Action("metabolize"), "", &["立即代谢","新陈代谢","清理电脑","清理垃圾","瘦身","清缓存","腾空间","吐纳"]),
        builtin("act-archive", "打开下载归档", "打开 Downloads\\_归档 文件夹", EntryKind::Action("archive"), "", &["下载归档","找下载","看归档","下载文件","downloads"]),
        builtin("act-log", "查看代谢早报日志", "用记事本打开 metabolize.log", EntryKind::Action("log"), "", &["早报","日志","代谢记录","看日志","总结"]),
        builtin("act-restore-icons", "恢复桌面快捷方式", "把之前收起的快捷方式放回桌面", EntryKind::Action("restore-shortcuts"), "", &["恢复快捷方式","还原桌面图标","放回快捷方式","把快捷方式恢复"]),
        builtin("act-hide-taskbar", "隐藏任务栏", "把底部任务栏藏起来，留出纯净桌面", EntryKind::Action("hide-taskbar"), "", &["隐藏任务栏","任务栏隐藏","藏起任务栏","收起任务栏","把任务栏藏起来","隐藏底部栏","隐藏下面的栏","去掉任务栏","关闭任务栏","隐藏这个栏","下面那条栏","任务栏太碍眼","把任务栏收起来"]),
        builtin("act-show-taskbar", "显示任务栏", "恢复底部任务栏", EntryKind::Action("show-taskbar"), "", &["显示任务栏","任务栏显示","恢复任务栏","打开任务栏","把任务栏放出来","显示底部栏","恢复下面的栏","把任务栏显示出来","任务栏回来"]),
        builtin("sys-calc", "计算器", "Windows 系统计算器", EntryKind::App, "calc.exe", &["计算器","算账","算一下","calc"]),
        builtin("sys-notepad", "记事本", "快速草稿与纯文本编辑", EntryKind::App, "notepad.exe", &["记事本","写草稿","文本","notepad"]),
        builtin("sys-settings", "Windows 系统设置", "网络、显示、蓝牙与系统设置", EntryKind::App, "ms-settings:", &["系统设置","设置","连wifi","蓝牙","改分辨率","windows设置"]),
        builtin("sys-explorer", "文件资源管理器", "打开此电脑与磁盘目录", EntryKind::App, "explorer.exe", &["此电脑","我的电脑","资源管理器","看盘","打开文件","c盘","d盘"]),
        builtin("sys-taskmgr", "任务管理器", "查看进程与系统资源占用", EntryKind::App, "taskmgr.exe", &["任务管理器","看进程","电脑卡","杀进程","taskmgr"]),
    ]
}

// ---------- 网页版兜底 ----------

struct WebApp {
    id: &'static str,
    name: &'static str,
    url: &'static str,
    aliases: &'static [&'static str],
}

const WEB_APPS: &[WebApp] = &[
    WebApp { id: "web-xiaohongshu", name: "小红书", url: "https://www.xiaohongshu.com", aliases: &["小红书", "xiaohongshu", "rednote"] },
    WebApp { id: "web-weibo", name: "微博", url: "https://weibo.com", aliases: &["微博", "weibo"] },
    WebApp { id: "web-zhihu", name: "知乎", url: "https://www.zhihu.com", aliases: &["知乎", "zhihu"] },
    WebApp { id: "web-bilibili", name: "哔哩哔哩", url: "https://www.bilibili.com", aliases: &["哔哩哔哩", "b站", "bilibili", "bili"] },
    WebApp { id: "web-douyin", name: "抖音", url: "https://www.douyin.com", aliases: &["抖音", "douyin"] },
    WebApp { id: "web-kuaishou", name: "快手", url: "https://www.kuaishou.com", aliases: &["快手", "kuaishou"] },
    WebApp { id: "web-taobao", name: "淘宝", url: "https://www.taobao.com", aliases: &["淘宝", "taobao"] },
    WebApp { id: "web-jd", name: "京东", url: "https://www.jd.com", aliases: &["京东", "jd"] },
    WebApp { id: "web-pdd", name: "拼多多", url: "https://www.pinduoduo.com", aliases: &["拼多多", "pdd"] },
    WebApp { id: "web-meituan", name: "美团", url: "https://www.meituan.com", aliases: &["美团", "meituan"] },
    WebApp { id: "web-dianping", name: "大众点评", url: "https://www.dianping.com", aliases: &["大众点评", "dianping"] },
    WebApp { id: "web-ctrip", name: "携程", url: "https://www.ctrip.com", aliases: &["携程", "ctrip"] },
    WebApp { id: "web-12306", name: "12306", url: "https://www.12306.cn", aliases: &["12306", "铁路12306"] },
    WebApp { id: "web-douban", name: "豆瓣", url: "https://www.douban.com", aliases: &["豆瓣", "douban"] },
    WebApp { id: "web-netease-music", name: "网易云音乐", url: "https://music.163.com", aliases: &["网易云音乐", "网易云", "netease music"] },
    WebApp { id: "web-qq-music", name: "QQ音乐", url: "https://y.qq.com", aliases: &["qq音乐", "qqmusic"] },
    WebApp { id: "web-tencent-video", name: "腾讯视频", url: "https://v.qq.com", aliases: &["腾讯视频"] },
    WebApp { id: "web-iqiyi", name: "爱奇艺", url: "https://www.iqiyi.com", aliases: &["爱奇艺", "iqiyi"] },
    WebApp { id: "web-youku", name: "优酷", url: "https://www.youku.com", aliases: &["优酷", "youku"] },
    WebApp { id: "web-feishu", name: "飞书", url: "https://www.feishu.cn", aliases: &["飞书", "feishu", "lark"] },
    WebApp { id: "web-dingtalk", name: "钉钉", url: "https://www.dingtalk.com", aliases: &["钉钉", "dingtalk"] },
    WebApp { id: "web-wecom", name: "企业微信", url: "https://work.weixin.qq.com", aliases: &["企业微信", "企微", "wecom"] },
    WebApp { id: "web-wechat", name: "微信", url: "https://wx.qq.com", aliases: &["微信", "wechat"] },
    WebApp { id: "web-github", name: "GitHub", url: "https://github.com", aliases: &["github", "gh"] },
    WebApp { id: "web-claude", name: "Claude", url: "https://claude.ai", aliases: &["claude", "克劳德"] },
    WebApp { id: "web-chatgpt", name: "ChatGPT", url: "https://chatgpt.com", aliases: &["chatgpt", "gpt"] },
    WebApp { id: "web-youtube", name: "YouTube", url: "https://www.youtube.com", aliases: &["youtube", "油管"] },
    WebApp { id: "web-x", name: "X", url: "https://x.com", aliases: &["x.com", "twitter", "推特"] },
    WebApp { id: "web-baidu", name: "百度", url: "https://www.baidu.com", aliases: &["百度", "baidu"] },
    WebApp { id: "web-google", name: "Google", url: "https://www.google.com", aliases: &["google", "谷歌"] },
    WebApp { id: "web-bing", name: "必应", url: "https://www.bing.com", aliases: &["bing", "必应"] },
];

fn web_entries() -> Vec<CatalogEntry> {
    WEB_APPS
        .iter()
        .map(|app| {
            let mut tags = vec![
                app.name.to_lowercase(),
                "网页版".to_string(),
                "官网".to_string(),
            ];
            for alias in app.aliases {
                tags.push(alias.to_lowercase());
            }
            dedupe(&mut tags);
            CatalogEntry {
                id: app.id.to_string(),
                name: format!("{}（网页版）", app.name),
                hint: format!("网页版 · {}", app.url),
                kind: EntryKind::App,
                launch_path: app.url.to_string(),
                target_path: app.url.to_string(),
                arguments: String::new(),
                work_dir: String::new(),
                scope: "web".to_string(),
                tags,
            }
        })
        .collect()
}

fn normalize_web_query(text: &str) -> String {
    let mut value = text.trim().to_lowercase();
    loop {
        let before = value.clone();
        for prefix in ["请帮我", "帮我", "请", "麻烦", "打开", "启动", "开一下", "开启", "运行", "进入"] {
            if let Some(rest) = value.strip_prefix(prefix) {
                value = rest.trim().to_string();
            }
        }
        for suffix in ["网页版", "官网", "网站", "一下", "吧", "呀", "啊", "的"] {
            if let Some(rest) = value.strip_suffix(suffix) {
                value = rest.trim().to_string();
            }
        }
        if value == before {
            break;
        }
    }
    value.trim().to_string()
}

fn find_web_app(query: &str) -> Option<&'static WebApp> {
    let keyword = normalize_web_query(query);
    if keyword.chars().count() < 2 {
        return None;
    }
    if let Some(app) = WEB_APPS
        .iter()
        .find(|app| app.aliases.iter().any(|alias| alias.to_lowercase() == keyword))
    {
        return Some(app);
    }
    WEB_APPS.iter().find(|app| {
        app.aliases.iter().any(|alias| {
            let alias = alias.to_lowercase();
            keyword.contains(&alias) || alias.contains(&keyword)
        })
    })
}

#[tauri::command]
pub fn open_web_app(query: String) -> Result<String, String> {
    let Some(app) = find_web_app(&query) else {
        return Err(format!("没有收录「{query}」的网页版"));
    };
    conversation::log("网页", &format!("{} {}", app.name, app.url));
    win32::shell_open(app.url, "", "")?;
    Ok(format!("已打开网页版：{}", app.name))
}

// ---------- 加载 ----------

struct Catalog {
    root: PathBuf,
    entries: Vec<CatalogEntry>,
    usage: HashMap<String, i64>,
}

static CATALOG: OnceLock<Mutex<Catalog>> = OnceLock::new();

fn catalog() -> &'static Mutex<Catalog> {
    CATALOG.get_or_init(|| Mutex::new(load_catalog()))
}

fn strip_bom(bytes: &[u8]) -> &[u8] {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        &bytes[3..]
    } else {
        bytes
    }
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(strip_bom(&bytes)).ok()
}

fn load_usage(root: &Path) -> HashMap<String, i64> {
    read_json(&root.join("apps-usage.json")).unwrap_or_default()
}

fn save_usage(root: &Path, usage: &HashMap<String, i64>) {
    let Ok(json) = serde_json::to_string_pretty(usage) else {
        return;
    };
    let mut bytes = Vec::with_capacity(json.len() + 3);
    bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    bytes.extend_from_slice(json.as_bytes());
    if let Err(e) = std::fs::write(root.join("apps-usage.json"), bytes) {
        logging::log(&format!("semantic: 保存用量失败 {e}"));
    }
}

fn load_catalog() -> Catalog {
    let root = paths::data_root();
    let usage = load_usage(&root);
    let mut entries = builtin_entries();
    match read_json::<Vec<IndexEntry>>(&root.join("apps-index.json")) {
        Some(index) => entries.extend(index.into_iter().map(build_entry)),
        None => logging::log("semantic: apps-index.json 未加载"),
    }
    entries.extend(web_entries());
    Catalog {
        root,
        entries,
        usage,
    }
}

fn pattern_matches(pattern: &str, name_lower: &str) -> bool {
    let anchor_start = pattern.starts_with('^');
    let anchor_end = pattern.ends_with('$');
    let mut literal = pattern.trim_start_matches('^').trim_end_matches('$').to_string();
    literal = literal.replace("\\+", "+").replace("\\.", ".");
    let literal = literal.to_lowercase();
    match (anchor_start, anchor_end) {
        (true, true) => name_lower == literal,
        (true, false) => name_lower.starts_with(&literal),
        (false, true) => name_lower.ends_with(&literal),
        (false, false) => name_lower.contains(&literal),
    }
}

fn dedupe(tags: &mut Vec<String>) {
    let mut seen = std::collections::HashSet::new();
    tags.retain(|tag| seen.insert(tag.clone()));
}

fn build_entry(item: IndexEntry) -> CatalogEntry {
    let name_lower = item.name.to_lowercase();
    let mut hint = if item.scope == "user" || item.scope == "public" {
        "桌面应用快捷方式"
    } else {
        "开始菜单应用"
    }
    .to_string();

    let mut tags = vec![name_lower.clone()];
    for token in name_lower.split(|c: char| c.is_whitespace() || c == '-' || c == '_' || c == '.') {
        if token.chars().count() >= 2 {
            tags.push(token.to_string());
        }
    }
    for profile in PROFILES {
        if pattern_matches(profile.pattern, &name_lower) {
            hint = profile.hint.to_string();
            for tag in profile.tags {
                tags.push(tag.to_lowercase());
            }
            break;
        }
    }
    dedupe(&mut tags);

    CatalogEntry {
        id: item.id,
        name: item.name,
        hint,
        kind: EntryKind::App,
        launch_path: item.launch_path,
        target_path: item.target_path,
        arguments: item.arguments,
        work_dir: item.work_dir,
        scope: item.scope,
        tags,
    }
}

// ---------- 查询理解与评分 ----------

fn is_chat_query(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.ends_with('?') || trimmed.ends_with('？') {
        return true;
    }
    let lower = trimmed.to_lowercase();
    const STARTS: &[&str] = &[
        "问奕舒", "奕舒", "请问", "解释", "为什么", "为啥", "怎么会", "怎么办", "如何",
        "什么是", "帮我写", "帮我分析", "帮我总结", "帮我查", "推荐",
    ];
    if STARTS.iter().any(|p| lower.starts_with(p)) {
        return true;
    }
    const CONTAINS: &[&str] = &[
        "为什么", "怎么这么", "卡不卡", "占用多少", "怎么解决", "好不好用", "卸掉", "删除",
    ];
    const LAUNCH_STARTS: &[&str] = &["打开", "启动", "开一下", "开启", "运行", "去", "用"];
    if CONTAINS.iter().any(|p| lower.contains(p))
        && !LAUNCH_STARTS.iter().any(|p| lower.starts_with(p))
    {
        return true;
    }
    false
}

fn normalize_core(lower: &str) -> String {
    let mut text = lower.trim().to_string();

    for prefix in ["帮我", "请帮我", "麻烦", "我想", "我要", "给我", "能", "可以"] {
        if text.starts_with(prefix) {
            text = text[prefix.len()..].to_string();
            break;
        }
    }
    text = text.trim_start().to_string();

    for verb in ["打开", "启动", "开一下", "开启", "运行", "进入", "切换", "使用", "用一下", "看看", "找一下"] {
        if text.starts_with(verb) {
            text = text[verb.len()..].to_string();
            break;
        }
    }
    text = text.trim_start().to_string();

    for suffix in ["一下", "一个", "这个", "那个", "软件", "应用", "程序", "工具", "吧", "呀", "啊", "呢", "的"] {
        if text.ends_with(suffix) {
            let keep = text.len() - suffix.len();
            text.truncate(keep);
            break;
        }
    }

    let text = text.trim().to_string();
    if text.is_empty() {
        lower.trim().to_string()
    } else {
        text
    }
}

fn make_ngrams(core: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in core.split(|c: char| {
        c.is_whitespace() || matches!(c, ',' | '，' | '。' | '！' | '!')
    }) {
        if word.is_empty() {
            continue;
        }
        let chars: Vec<char> = word.chars().collect();
        if chars.len() >= 2 {
            if !out.iter().any(|n| n == word) {
                out.push(word.to_string());
            }
            if chars.iter().any(|c| ('\u{4E00}'..='\u{9FA5}').contains(c)) {
                for i in 0..chars.len() - 1 {
                    let gram: String = chars[i..i + 2].iter().collect();
                    if !out.iter().any(|n| n == &gram) {
                        out.push(gram);
                    }
                }
            }
        }
    }
    out
}

fn score_entry(
    entry: &CatalogEntry,
    core: &str,
    lower: &str,
    ngrams: &[String],
    usage: &HashMap<String, i64>,
) -> i64 {
    let mut score: i64 = 0;
    let name_lower = entry.name.to_lowercase();
    let core_len = core.chars().count() as i64;
    let name_len = name_lower.chars().count() as i64;

    if core == name_lower || lower == name_lower {
        score += 50;
    } else if name_lower.starts_with(core) {
        score += 32;
    } else if name_lower.contains(core) && core_len >= 2 {
        score += 24;
    } else if core.contains(&name_lower) && name_len >= 2 {
        score += 22;
    }

    for tag in &entry.tags {
        let tag_len = tag.chars().count() as i64;
        if tag_len < 2 {
            continue;
        }
        if core == tag {
            score += 34;
        } else if core.contains(tag) || lower.contains(tag) {
            score += 18 + std::cmp::min(10, tag_len * 2);
        } else if tag.contains(core) && core_len >= 2 {
            score += 14 + std::cmp::min(6, core_len * 2);
        }
    }

    if !ngrams.is_empty() {
        let mut hits = 0;
        for gram in ngrams {
            if name_lower.contains(gram) || entry.tags.iter().any(|tag| tag.contains(gram)) {
                hits += 1;
            }
        }
        if hits > 0 {
            score += std::cmp::min(24, hits * 6);
        }
    }

    if score <= 0 {
        return 0;
    }
    if matches!(entry.scope.as_str(), "user" | "public" | "builtin") {
        score += 4;
    }
    if let Some(count) = usage.get(&entry.id) {
        score += std::cmp::min(12, count * 2);
    }
    if score >= 12 {
        score
    } else {
        0
    }
}

/// 隐藏/显示任务栏是互斥动作，别在同一句里同时给出相反候选。
fn contradicts_taskbar_intent(entry: &CatalogEntry, lower: &str) -> bool {
    let wants_show = ["显示", "恢复", "打开", "出来", "放出来"]
        .iter()
        .any(|word| lower.contains(word));
    let wants_hide = ["隐藏", "藏", "收起", "去掉", "关闭", "收起来"]
        .iter()
        .any(|word| lower.contains(word));
    match entry.id.as_str() {
        "act-hide-taskbar" => wants_show && !wants_hide,
        "act-show-taskbar" => wants_hide && !wants_show,
        _ => false,
    }
}

fn find_matches_in(
    entries: &[CatalogEntry],
    usage: &HashMap<String, i64>,
    query: &str,
    limit: usize,
) -> Vec<CatalogEntry> {
    let text = query.trim();
    if text.is_empty() {
        return Vec::new();
    }
    let lower = text.to_lowercase();
    let core = normalize_core(&lower);
    let ngrams = make_ngrams(&core);

    let mut scored: Vec<(i64, usize, &CatalogEntry)> = entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            if contradicts_taskbar_intent(entry, &lower) {
                return None;
            }
            let score = score_entry(entry, &core, &lower, &ngrams, usage);
            (score > 0).then_some((score, index, entry))
        })
        .collect();

    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, _, entry)| entry.clone())
        .collect()
}

// ---------- 命令 ----------

#[derive(serde::Serialize)]
pub struct SemanticMatch {
    pub id: String,
    pub name: String,
    pub hint: String,
    pub kind: String,
}

#[derive(serde::Serialize)]
pub struct SemanticSearch {
    pub is_chat: bool,
    pub matches: Vec<SemanticMatch>,
}

#[tauri::command]
pub fn semantic_search(query: String) -> SemanticSearch {
    let is_chat = is_chat_query(&query);
    let guard = catalog().lock().unwrap_or_else(|e| e.into_inner());
    let matches = find_matches_in(&guard.entries, &guard.usage, &query, 3)
        .into_iter()
        .map(|entry| SemanticMatch {
            id: entry.id,
            name: entry.name,
            hint: entry.hint,
            kind: match entry.kind {
                EntryKind::App => "app".to_string(),
                EntryKind::Action(_) => "action".to_string(),
            },
        })
        .collect();
    SemanticSearch { is_chat, matches }
}

fn resolve_launch(entry: &CatalogEntry) -> String {
    let launch = entry.launch_path.trim();
    let special = ["calc.exe", "notepad.exe", "explorer.exe", "taskmgr.exe", "ms-", "http", "https"]
        .iter()
        .any(|item| launch.eq_ignore_ascii_case(item));
    if !launch.is_empty() && (special || Path::new(launch).exists()) {
        launch.to_string()
    } else {
        entry.target_path.trim().to_string()
    }
}

#[tauri::command]
pub fn launch_semantic(id: String) -> Result<String, String> {
    let entry = {
        let mut guard = catalog().lock().unwrap_or_else(|e| e.into_inner());
        let index = guard
            .entries
            .iter()
            .position(|entry| entry.id == id)
            .ok_or_else(|| format!("找不到条目 {id}"))?;
        let entry = guard.entries[index].clone();
        if matches!(entry.kind, EntryKind::App) {
            *guard.usage.entry(entry.id.clone()).or_insert(0) += 1;
            let root = guard.root.clone();
            let usage = guard.usage.clone();
            drop(guard);
            save_usage(&root, &usage);
        }
        entry
    };

    conversation::log("操作", &format!("{}（{}）", entry.name, entry.id));

    match &entry.kind {
        EntryKind::Action(action) => match *action {
            "metabolize" => {
                system::start_metabolize()?;
                Ok("正在做深度新陈代谢（清缓存 · 归档下载）…".to_string())
            }
            "archive" => {
                system::open_archive()?;
                Ok("已打开下载归档目录".to_string())
            }
            "log" => {
                system::open_log()?;
                Ok("已打开新陈代谢日志".to_string())
            }
            "restore-shortcuts" => {
                let count = system::restore_shortcuts()?;
                Ok(format!("已将 {count} 个快捷方式恢复到桌面"))
            }
            "hide-taskbar" => {
                state::TASKBAR_HIDDEN.store(true, Ordering::Relaxed);
                let count = win32::set_taskbar_visible(false);
                Ok(format!("任务栏已隐藏（{count} 块屏幕）· Alt+Shift+T 可恢复"))
            }
            "show-taskbar" => {
                state::TASKBAR_HIDDEN.store(false, Ordering::Relaxed);
                let count = win32::set_taskbar_visible(true);
                Ok(format!("任务栏已恢复（{count} 块屏幕）"))
            }
            other => Err(format!("未知动作 {other}")),
        },
        EntryKind::App => {
            let launch = resolve_launch(&entry);
            let web_fallback = || -> Result<String, String> {
                if let Some(app) = find_web_app(&entry.name) {
                    win32::shell_open(app.url, "", "")?;
                    Ok(format!("本地应用不可用，已打开网页版：{}", app.name))
                } else {
                    Err(format!("本地应用不可用，且没有收录「{}」的网页版", entry.name))
                }
            };
            if launch.is_empty() {
                return web_fallback();
            }
            let arguments = if entry.launch_path.to_lowercase().ends_with(".exe")
                && !entry.arguments.trim().is_empty()
            {
                entry.arguments.as_str()
            } else {
                ""
            };
            match win32::shell_open(&launch, arguments, &entry.work_dir) {
                Ok(()) => Ok(format!("猜你想开 [{}] · 已为你启动", entry.name)),
                Err(error) => web_fallback().or(Err(error)),
            }
        }
    }
}

// ---------- 单测 ----------

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, name: &str, tags: &[&str], scope: &str) -> CatalogEntry {
        CatalogEntry {
            id: id.to_string(),
            name: name.to_string(),
            hint: String::new(),
            kind: EntryKind::App,
            launch_path: String::new(),
            target_path: String::new(),
            arguments: String::new(),
            work_dir: String::new(),
            scope: scope.to_string(),
            tags: tags.iter().map(|t| t.to_lowercase()).collect(),
        }
    }

    fn fixture() -> Vec<CatalogEntry> {
        vec![
            entry("user-wechat", "微信", &["微信", "wechat", "聊天", "发消息"], "user"),
            entry("start-meeting", "腾讯会议", &["开会", "会议", "视频会议"], "start"),
            entry("user-charles", "Charles", &["charles", "抓包", "http", "网络调试"], "user"),
            entry("user-cursor", "Cursor", &["cursor", "写代码", "编程", "编辑器"], "user"),
            CatalogEntry {
                id: "act-metabolize".to_string(),
                name: "立即新陈代谢".to_string(),
                hint: String::new(),
                kind: EntryKind::Action("metabolize"),
                launch_path: String::new(),
                target_path: String::new(),
                arguments: String::new(),
                work_dir: String::new(),
                scope: "builtin".to_string(),
                tags: ["立即代谢", "清理", "清缓存", "清垃圾"]
                    .iter()
                    .map(|t| t.to_string())
                    .collect(),
            },
            CatalogEntry {
                id: "act-hide-taskbar".to_string(),
                name: "隐藏任务栏".to_string(),
                hint: String::new(),
                kind: EntryKind::Action("hide-taskbar"),
                launch_path: String::new(),
                target_path: String::new(),
                arguments: String::new(),
                work_dir: String::new(),
                scope: "builtin".to_string(),
                tags: ["隐藏任务栏", "任务栏隐藏", "藏起任务栏", "把任务栏藏起来", "隐藏这个栏"]
                    .iter()
                    .map(|t| t.to_string())
                    .collect(),
            },
            CatalogEntry {
                id: "act-show-taskbar".to_string(),
                name: "显示任务栏".to_string(),
                hint: String::new(),
                kind: EntryKind::Action("show-taskbar"),
                launch_path: String::new(),
                target_path: String::new(),
                arguments: String::new(),
                work_dir: String::new(),
                scope: "builtin".to_string(),
                tags: ["显示任务栏", "恢复任务栏", "把任务栏放出来"]
                    .iter()
                    .map(|t| t.to_string())
                    .collect(),
            },
        ]
    }

    #[test]
    fn strip_bom_works() {
        assert_eq!(strip_bom(&[0xEF, 0xBB, 0xBF, b'{', b'}']), b"{}");
        assert_eq!(strip_bom(b"{}"), b"{}");
    }

    #[test]
    fn chat_intent_matches_old_rules() {
        assert!(is_chat_query(""));
        assert!(is_chat_query("为什么电脑卡？"));
        assert!(is_chat_query("微信为什么打不开"));
        assert!(is_chat_query("帮我分析一下这个"));
        assert!(!is_chat_query("打开微信"));
        assert!(!is_chat_query("开会"));
        // 旧版规则：以「打开」开头时，即使含「为什么」也不算聊天
        assert!(!is_chat_query("打开为什么"));
    }

    #[test]
    fn normalize_strips_polite_and_launch_words() {
        assert_eq!(normalize_core("打开微信"), "微信");
        assert_eq!(normalize_core("帮我打开微信"), "微信");
        assert_eq!(normalize_core("请帮我打开微信"), "微信");
        assert_eq!(normalize_core("打开微信吧"), "微信");
        assert_eq!(normalize_core("微信"), "微信");
    }

    #[test]
    fn finds_expected_top_matches() {
        let entries = fixture();
        let usage = HashMap::new();
        let top = |query: &str| {
            find_matches_in(&entries, &usage, query, 1)
                .first()
                .map(|entry| entry.name.clone())
        };
        assert_eq!(top("打开微信").as_deref(), Some("微信"));
        assert_eq!(top("开会").as_deref(), Some("腾讯会议"));
        assert_eq!(top("抓包").as_deref(), Some("Charles"));
        assert_eq!(top("写代码").as_deref(), Some("Cursor"));
        assert_eq!(top("清理一下").as_deref(), Some("立即新陈代谢"));
        assert_eq!(top("隐藏任务栏").as_deref(), Some("隐藏任务栏"));
        assert_eq!(top("把任务栏藏起来").as_deref(), Some("隐藏任务栏"));
        assert_eq!(top("显示任务栏").as_deref(), Some("显示任务栏"));
    }

    #[test]
    fn taskbar_actions_do_not_suggest_opposite_intent() {
        let entries = fixture();
        let usage = HashMap::new();
        let hide = find_matches_in(&entries, &usage, "隐藏任务栏", 3);
        assert_eq!(hide[0].name, "隐藏任务栏");
        assert!(!hide.iter().any(|entry| entry.name == "显示任务栏"));

        let show = find_matches_in(&entries, &usage, "把任务栏放出来", 3);
        assert_eq!(show[0].name, "显示任务栏");
        assert!(!show.iter().any(|entry| entry.name == "隐藏任务栏"));
    }

    #[test]
    fn normalizes_web_queries() {
        assert_eq!(normalize_web_query("打开小红书网页版"), "小红书");
        assert_eq!(normalize_web_query("帮我打开微信"), "微信");
        assert_eq!(normalize_web_query("小红书吧"), "小红书");
    }

    #[test]
    fn finds_known_web_apps() {
        assert_eq!(
            find_web_app("打开小红书").unwrap().url,
            "https://www.xiaohongshu.com"
        );
        assert_eq!(find_web_app("小红书").unwrap().name, "小红书");
        assert!(find_web_app("不存在的应用zz").is_none());
    }

    #[test]
    fn web_entries_are_in_catalog() {
        let entries = web_entries();
        assert!(entries.iter().any(|entry| entry.name.contains("小红书")));
    }

    #[test]
    fn usage_breaks_ties() {
        let entries = vec![
            entry("app-alpha", "Alpha", &["测试"], "user"),
            entry("app-beta", "Beta", &["测试"], "user"),
        ];
        let mut usage = HashMap::new();
        usage.insert("app-beta".to_string(), 2);
        let matches = find_matches_in(&entries, &usage, "测试", 2);
        assert_eq!(matches[0].name, "Beta");
    }

    #[test]
    #[ignore = "依赖本机真实的 apps-index.json，手动跑 parity 验证"]
    fn real_index_smoke() {
        let cat = load_catalog();
        for query in [
            "打开微信",
            "开会",
            "抓包",
            "写代码",
            "清理一下",
            "打开浏览器",
            "隐藏任务栏",
            "显示任务栏",
            "打开小红书",
        ] {
            let names: Vec<String> = find_matches_in(&cat.entries, &cat.usage, query, 3)
                .into_iter()
                .map(|entry| entry.name)
                .collect();
            println!("{query} -> {names:?}");
        }
    }
}
