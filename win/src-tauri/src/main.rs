// 用途：晾衣架 Windows 版的主程序。
//       1) 创建贴在屏幕顶端的透明窗口（逐像素透明、永远置顶、不抢焦点、不进 Alt-Tab）
//       2) 轮询系统光标，指针落在某张卡片上时临时取消点击穿透，其余时候整窗穿透
//       3) 监听剪贴板，把文字 / 链接 / 图片发给前端挂到线上
//       4) 托盘图标与菜单（退出）
// 调用时机：开机自启或用户双击 exe 时由系统拉起，之后常驻。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager, PhysicalPosition, PhysicalSize};

/// 窗口高度（逻辑点）。比带子本身（约 210）高，给掉落的卡片留出下坠空间：
/// 多出来的那片完全透明且点击穿透，不会挡住桌面上的任何操作。
const WINDOW_HEIGHT: f64 = 640.0;

/// 指针落在卡片外接矩形外扩这么多点以内，就认为「在卡片上」。
/// 稍留余量，避免手抖时穿透状态来回跳。
const HIT_SLOP: f64 = 2.0;

/// 前端每帧报上来的卡片矩形（窗口内 CSS 坐标：x, y, w, h）。
static HIT_RECTS: Mutex<Vec<[f64; 4]>> = Mutex::new(Vec::new());

/// 原生窗口句柄，光标线程要用它切穿透样式。
static HWND_RAW: AtomicIsize = AtomicIsize::new(0);

/// 当前是否处于「整窗穿透」状态，避免重复调用 SetWindowLongPtr。
static CLICK_THROUGH: AtomicBool = AtomicBool::new(true);

/// 剪贴板内容的指纹，用来判断「变了没有」。
static CLIP_HASH: AtomicU64 = AtomicU64::new(0);

/// ——— 设置 ———
/// 存在 `%APPDATA%\liangyijia\settings.json`（旧版本是 settings.txt，启动时迁移一次）。
/// 字段名和前端 settings.js 用的 JSON 同名，改一个地方就行。

/// 一条下载通道。`direct` 表示 GitHub 直连（不加镜像前缀）。
#[derive(Clone, Serialize, Deserialize, Debug)]
struct Channel {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    prefix: String,
    #[serde(default = "yes")]
    enabled: bool,
    #[serde(default)]
    builtin: bool,
    #[serde(default)]
    direct: bool,
}

fn yes() -> bool { true }
fn default_size() -> String { "medium".into() }
fn default_peek() -> u32 { 3 }

/// 内置下载通道：顺序即优先级。默认顺序和设置窗口里那四条一致：
/// ghfast.top → gh-proxy.com → ghproxy.net → GitHub 直连。
fn default_channels() -> Vec<Channel> {
    vec![
        Channel { id: "ghfast".into(), name: "ghfast.top".into(), prefix: "https://ghfast.top/".into(), enabled: true, builtin: true, direct: false },
        Channel { id: "ghproxy".into(), name: "gh-proxy.com".into(), prefix: "https://gh-proxy.com/".into(), enabled: true, builtin: true, direct: false },
        Channel { id: "ghnet".into(), name: "ghproxy.net".into(), prefix: "https://ghproxy.net/".into(), enabled: true, builtin: true, direct: false },
        Channel { id: "direct".into(), name: "GitHub 直连".into(), prefix: String::new(), enabled: true, builtin: true, direct: true },
    ]
}

#[derive(Clone, Serialize, Deserialize, Debug)]
struct Settings {
    /// 保留张数：0 = 一屏放得下几张就几张；25/50/100 = 保留这么多，超出掉最老那张。
    #[serde(default)]
    keep: u32,
    /// 一直显示：线常驻，不因为指针离开而收回。
    #[serde(default)]
    always: bool,
    /// 卡片尺寸 small / medium / large（对应 layout.js 的 SIZE_SCALES）
    #[serde(default = "default_size")]
    size: String,
    /// 挂上新内容时响一下（默认开，和 macOS 版的 soundOn 一致）
    #[serde(default = "yes")]
    sound: bool,
    /// 开机自启（写 HKCU Run 项）
    #[serde(default)]
    autostart: bool,
    /// 没开「一直显示」时，复制内容后线出现几秒（1～5，默认 3）。
    #[serde(default = "default_peek")]
    peek: u32,
    #[serde(default = "default_channels")]
    channels: Vec<Channel>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            keep: 0,
            always: false,
            size: default_size(),
            sound: true,
            autostart: false,
            peek: default_peek(),
            channels: default_channels(),
        }
    }
}

/// 运行时设置。用 `Mutex<Option<..>>` 而不是 OnceLock：不需要额外的初始化步骤。
static SETTINGS: Mutex<Option<Settings>> = Mutex::new(None);

/// 读写设置的统一入口（锁中毒也照样取出来，不让一个小问题把整个应用卡死）。
fn with_settings<R>(f: impl FnOnce(&mut Settings) -> R) -> R {
    let mut guard = SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
    let s = guard.get_or_insert_with(Settings::default);
    f(s)
}

fn settings_clone() -> Settings {
    with_settings(|s| s.clone())
}

fn settings_path() -> Option<std::path::PathBuf> {
    let base = std::env::var("APPDATA").ok()?;
    let dir = std::path::Path::new(&base).join("liangyijia");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir.join("settings.json"))
}

fn legacy_settings_path() -> Option<std::path::PathBuf> {
    let base = std::env::var("APPDATA").ok()?;
    Some(std::path::Path::new(&base).join("liangyijia").join("settings.txt"))
}

/// 读设置。没有 settings.json 就看旧版 settings.txt（keep= / always=），
/// 再没有就用默认值（保留一屏、只有复制时显示、中号、声音开、默认下载通道）。
fn load_settings() {
    let mut s = Settings::default();
    if let Some(p) = settings_path() {
        if let Ok(text) = std::fs::read_to_string(&p) {
            if let Ok(parsed) = serde_json::from_str::<Settings>(&text) {
                s = parsed;
            }
        } else if let Some(lp) = legacy_settings_path() {
            if let Ok(text) = std::fs::read_to_string(&lp) {
                for line in text.lines() {
                    if let Some(v) = line.strip_prefix("keep=") {
                        if let Ok(n) = v.trim().parse::<u32>() { s.keep = n; }
                    }
                    if let Some(v) = line.strip_prefix("always=") {
                        s.always = v.trim() == "1";
                    }
                }
            }
        }
    }
    // 坏配置兜底：通道列表空 / 没有一条启用 → 回默认，免得更新功能直接报废
    if s.channels.is_empty() || !s.channels.iter().any(|c| c.enabled) {
        s.channels = default_channels();
    }
    if !["small", "medium", "large"].contains(&s.size.as_str()) {
        s.size = default_size();
    }
    if !(1..=5).contains(&s.peek) {
        s.peek = default_peek();
    }
    *SETTINGS.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
}

/// 存设置。写失败不影响使用，顶多下次启动回到默认。
fn save_settings() {
    let Some(p) = settings_path() else { return };
    let s = settings_clone();
    if let Ok(text) = serde_json::to_string_pretty(&s) {
        let _ = std::fs::write(p, text);
    }
}

/// 托盘菜单里会被设置窗口改到的勾选项，存进 state 以便同步勾选状态。
struct TrayHandles {
    always: tauri::menu::CheckMenuItem<tauri::Wry>,
    keep: Vec<tauri::menu::CheckMenuItem<tauri::Wry>>,
    size: Vec<tauri::menu::CheckMenuItem<tauri::Wry>>,
}

/// 设置变了：通知两个窗口，并把托盘菜单的勾选同步过来。
/// `before` 用来判断哪一项真的变了（只给对应窗口发事件）。
fn notify_settings_changed(app: &tauri::AppHandle, before: &Settings, after: &Settings) {
    if before.keep != after.keep {
        let _ = app.emit_to("line", "keep-changed", after.keep);
    }
    if before.always != after.always {
        let _ = app.emit_to("line", "always-changed", after.always);
    }
    if before.size != after.size {
        let _ = app.emit_to("line", "size-changed", after.size.clone());
    }
    if before.peek != after.peek {
        let _ = app.emit_to("line", "peek-changed", after.peek);
    }
    // 两个窗口都发一份完整设置：settings 窗口用来同步托盘那边的改动
    let _ = app.emit_to("line", "settings-changed", after.clone());
    let _ = app.emit_to("settings", "settings-changed", after.clone());

    // 托盘菜单的勾选跟着改（不然从设置窗口改了、托盘菜单还停在旧勾）
    if let Some(h) = app.try_state::<TrayHandles>() {
        let _ = h.always.set_checked(after.always);
        for (i, item) in h.keep.iter().enumerate() {
            let v = [0u32, 25, 50, 100][i.min(3)];
            let _ = item.set_checked(v == after.keep);
        }
        for (i, item) in h.size.iter().enumerate() {
            let v = ["small", "medium", "large"][i.min(2)];
            let _ = item.set_checked(v == after.size);
        }
    }
}

/// 把一段 patch（JSON）应用到设置上。字段名和 Settings 一致；不合法/不发就别动。
fn apply_settings_patch(s: &mut Settings, patch: &serde_json::Value) {
    if let Some(v) = patch.get("keep").and_then(|v| v.as_u64()) {
        s.keep = v as u32;
    }
    if let Some(v) = patch.get("always").and_then(|v| v.as_bool()) {
        s.always = v;
    }
    if let Some(v) = patch.get("size").and_then(|v| v.as_str()) {
        if ["small", "medium", "large"].contains(&v) {
            s.size = v.to_string();
        }
    }
    if let Some(v) = patch.get("sound").and_then(|v| v.as_bool()) {
        s.sound = v;
    }
    if let Some(v) = patch.get("autostart").and_then(|v| v.as_bool()) {
        s.autostart = v;
    }
    if let Some(v) = patch.get("peek").and_then(|v| v.as_u64()) {
        s.peek = v.clamp(1, 5) as u32;
    }
    if let Some(v) = patch.get("channels") {
        if let Ok(list) = serde_json::from_value::<Vec<Channel>>(v.clone()) {
            // 至少保留一条启用的通道，否则更新功能就断了
            if list.iter().any(|c| c.enabled) {
                s.channels = list;
            }
        }
    }
}

/// 托盘菜单改设置：更新 state → 存盘 → 同步托盘勾选 + 通知窗口。
fn set_settings(app: &tauri::AppHandle, f: impl FnOnce(&mut Settings)) {
    let before = settings_clone();
    let after = with_settings(|s| { f(s); s.clone() });
    save_settings();
    if before.autostart != after.autostart {
        set_autostart(after.autostart);
    }
    notify_settings_changed(app, &before, &after);
}

/// 开机自启：写 / 删 HKCU\...\Run 项（当前用户，不需要管理员）。
fn set_autostart(on: bool) {
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    let mut cmd = std::process::Command::new("reg.exe");
    if on {
        match std::env::current_exe() {
            Ok(exe) => {
                cmd.args(["add", key, "/v", "LiangYiJia", "/t", "REG_SZ", "/d"])
                    .arg(exe.to_string_lossy().to_string())
                    .arg("/f");
            }
            Err(_) => return,
        }
    } else {
        cmd.args(["delete", key, "/v", "LiangYiJia", "/f"]);
    }
    hide_console(&mut cmd);
    let _ = cmd.output();
}

/// 子进程一律不弹黑窗（cmd / curl / powershell / reg 都是）。
fn hide_console(cmd: &mut std::process::Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
}

/// 前端是否已经注册好事件监听。
/// 剪贴板线程必须等它变 true 才开始读剪贴板 —— 否则启动那一刻的内容会在
/// 页面还没准备好的时候被 emit 掉，事件丢掉、卡片也就没了（实测踩过）。
static FRONTEND_READY: AtomicBool = AtomicBool::new(false);

/// 窗口左上角的物理坐标与缩放系数。
/// 启动时算一次存下来：光标线程每秒要跑 60 圈，如果每圈都去问系统窗口位置，
/// 循环会被拖慢到几十毫秒一轮，短促的点击就被漏掉了（实测过）。
static WIN_ORIGIN_X: AtomicI32 = AtomicI32::new(0);
static WIN_ORIGIN_Y: AtomicI32 = AtomicI32::new(0);
static WIN_SCALE_BITS: AtomicU64 = AtomicU64::new(0);

#[cfg(target_os = "windows")]
mod platform {
    use windows_sys::Win32::Foundation::{HWND, POINT};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetWindowLongPtrW, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos,
        GWL_EXSTYLE,
        HWND_TOPMOST, LWA_ALPHA, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };

    /// tauri 用的是 windows crate 的 HWND（isize 包装），windows-sys 用的是裸指针。
    /// 两者内存布局一致，直接按数值转，避免两个 crate 版本互相牵制。
    pub fn as_hwnd(raw: isize) -> HWND {
        raw as HWND
    }

    /// 扩展样式在 windows-sys 里是 u32（WINDOW_EX_STYLE），不是 i32。
    fn ex_style(hwnd: HWND) -> u32 {
        unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 }
    }

    fn set_ex_style(hwnd: HWND, style: u32) {
        unsafe {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style as isize);
            // 改完扩展样式必须让窗口重算边框，否则新样式不生效。
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }

    /// 一次性把窗口调成「工具窗」形态：
    /// - WS_EX_TOOLWINDOW  不出现在 Alt-Tab 和任务栏里（skipTaskbar 只管任务栏）
    /// - WS_EX_NOACTIVATE  点它也不会把前台程序切走，这是「不抢焦点」的关键
    /// - HWND_TOPMOST      永远压在普通窗口上面
    pub fn apply(hwnd: HWND) {
        let style = ex_style(hwnd) | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        set_ex_style(hwnd, style);
        unsafe {
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    /// 切换整窗点击穿透。
    /// 穿透靠 WS_EX_LAYERED + WS_EX_TRANSPARENT 这一对；分层窗口必须显式给一个
    /// 不透明度，否则窗口会变成全透明（看不见），所以顺手设成 255。
    pub fn set_click_through(hwnd: HWND, through: bool) {
        let mut style = ex_style(hwnd);
        if through {
            style |= WS_EX_LAYERED | WS_EX_TRANSPARENT;
            unsafe {
                SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
            }
        } else {
            style &= !WS_EX_TRANSPARENT;
        }
        set_ex_style(hwnd, style);
    }

    /// 鼠标左键当前是否按下。用 GetAsyncKeyState 取最高位（0x8000 = 正被按住）。
    ///
    /// 为什么要自己查而不用 DOM 的 click：窗口带 WS_EX_NOACTIVATE，点击不会激活它，
    /// WebView2 因此收不到点击事件（实测前端一次都没触发）。自己轮询按键状态最稳，
    /// 而且和「指针在哪」用的是同一套轮询。
    pub fn left_button_down() -> bool {
        unsafe { (GetAsyncKeyState(VK_LBUTTON as i32) as u16 & 0x8000) != 0 }
    }

    /// 鼠标右键是否按下。用来做「钉住 / 取消钉住」（对应 macOS 版的右键菜单）。
    pub fn right_button_down() -> bool {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_RBUTTON;
        unsafe { (GetAsyncKeyState(VK_RBUTTON as i32) as u16 & 0x8000) != 0 }
    }

    /// 系统光标的物理坐标。屏幕左上角是 (0,0)。
    pub fn cursor_pos() -> (i32, i32) {
        let mut p = POINT { x: 0, y: 0 };
        unsafe {
            GetCursorPos(&mut p);
        }
        (p.x, p.y)
    }
}

/// 把启动时的窗口/屏幕实测值写到 %TEMP%\liangyijia.log。
/// 用途：Windows 上没法开 DevTools，多屏与 DPI 相关的怪问题只能靠这份日志对账。
/// 是否输出诊断日志。设 LIANGYIJIA_DEBUG=1 才开会写光标与按键的逐秒记录；
/// 正常运行时只留启动两行和错误，不会往 %TEMP% 里无限增长。
fn debug_on() -> bool {
    std::env::var("LIANGYIJIA_DEBUG").map(|v| v == "1").unwrap_or(false)
}

fn log_line(msg: &str) {
    use std::io::Write;
    let path = std::env::temp_dir().join("liangyijia.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{msg}");
    }
}

/// 前端判断指针不在卡片上时调用，把整窗变成点击穿透，桌面上的点按照常落到下面的程序。
#[tauri::command]
fn set_click_through(window: tauri::WebviewWindow, through: bool) {
    CLICK_THROUGH.store(through, Ordering::Relaxed);
    #[cfg(target_os = "windows")]
    {
        if let Ok(h) = window.hwnd() {
            platform::set_click_through(platform::as_hwnd(h.0 as isize), through);
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = window;
    }
}

/// 前端每帧把卡片的实际外接矩形报上来（窗口内 CSS 坐标）。
/// 光标线程拿它做命中判断，决定要不要临时取消穿透。
#[tauri::command]
fn set_hit_rects(rects: Vec<[f64; 4]>) {
    if let Ok(mut guard) = HIT_RECTS.lock() {
        *guard = rects;
    }
}

/// 把卡片原文写回系统剪贴板（对应 macOS 版「点卡片复制回原文」）。
///
/// 注意：写完之后要顺手更新指纹，否则剪贴板监听会把它当成「新内容」，
/// 同一段字会被挂成第二张卡。
#[tauri::command]
fn copy_text(text: String) -> Result<(), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    clipboard.set_text(text.clone()).map_err(|e| e.to_string())?;
    CLIP_HASH.store(fnv(text.as_bytes()), Ordering::Relaxed);
    Ok(())
}

/// 前端注册完监听后调一次，通知原生侧「可以开始投递事件了」。
#[tauri::command]
fn frontend_ready() {
    FRONTEND_READY.store(true, Ordering::Relaxed);
}

/// 前端启动时问一次当前保留张数（0 = 一屏）。
#[tauri::command]
fn keep_mode() -> u32 {
    with_settings(|s| s.keep)
}

/// 前端启动时问一次「一直显示」当前是开还是关。
#[tauri::command]
fn always_mode() -> bool {
    with_settings(|s| s.always)
}

/// 前端启动时问一次卡片尺寸（small / medium / large）。
#[tauri::command]
fn size_mode() -> String {
    with_settings(|s| s.size.clone())
}

/// 前端启动时问一次「复制后显示几秒」（1～5，默认 3）。
#[tauri::command]
fn peek_mode() -> u32 {
    with_settings(|s| s.peek)
}

/// 设置窗口读全量设置。
#[tauri::command]
fn get_settings() -> Settings {
    settings_clone()
}

/// 设置窗口改设置：写入 state → 存盘 → 同步托盘 + 通知 line 窗口，返回改完的整份设置。
#[tauri::command]
fn update_settings(app: tauri::AppHandle, patch: serde_json::Value) -> Settings {
    let before = settings_clone();
    let after = with_settings(|s| {
        apply_settings_patch(s, &patch);
        s.clone()
    });
    save_settings();
    if before.autostart != after.autostart {
        set_autostart(after.autostart);
    }
    notify_settings_changed(&app, &before, &after);
    after
}

/// 设置窗口的「清空线上的全部」：通知 line 窗口把卡片都取下来。
#[tauri::command]
fn clear_line(app: tauri::AppHandle) {
    let _ = app.emit_to("line", "clear-all", ());
}

/// 当前版本 / 架构 / 更新源。设置窗口开场读一次。
#[tauri::command]
fn app_info(app: tauri::AppHandle) -> serde_json::Value {
    serde_json::json!({
        "version": app.package_info().version.to_string(),
        "arch": std::env::consts::ARCH,
        "repo": UPDATE_REPO,
    })
}

// ——— 更新 ———
/// 更新源固定指向我们自己的仓库（GitHub Releases）。
const UPDATE_REPO: &str = "hwl513782273/LiangYiJia";

/// 当前构建对应的 Windows 安装包后缀（x64 / arm64 两个包）。
fn asset_suffix() -> &'static str {
    if cfg!(target_arch = "aarch64") { "-win-arm64.zip" } else { "-win-x64.zip" }
}

/// 版本比较：a 比 b 新返回 true。按数字段比（1.10 > 1.9），tag 的 v 前缀忽略。
fn version_gt(a: &str, b: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        s.trim().trim_start_matches('v')
            .split(|c: char| !c.is_ascii_digit())
            .filter(|p| !p.is_empty())
            .filter_map(|p| p.parse::<u64>().ok())
            .collect()
    };
    let (pa, pb) = (parse(a), parse(b));
    for i in 0..pa.len().max(pb.len()) {
        let (x, y) = (pa.get(i).copied().unwrap_or(0), pb.get(i).copied().unwrap_or(0));
        if x != y { return x > y; }
    }
    false
}

#[derive(Serialize)]
struct UpdateInfo {
    current: String,
    latest: String,
    tag: String,
    has_update: bool,
    page: String,
    asset: String,
    url: String,
    size: u64,
    notes: String,
}

/// 跑一次 curl.exe 取文本。失败时把 stderr / 退出码带回来。
fn curl_text(args: &[&str]) -> Result<String, String> {
    let mut cmd = std::process::Command::new("curl.exe");
    cmd.args(args);
    hide_console(&mut cmd);
    let out = cmd.output().map_err(|e| format!("无法运行 curl.exe：{e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let code = out.status.code().map(|c| c.to_string()).unwrap_or_else(|| "?".into());
        return Err(if err.is_empty() { format!("curl 退出码 {code}") } else { format!("curl：{err}") });
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// 检查更新：问 GitHub API 要最新 release，挑出当前架构的 zip。
/// 点「检查更新」时调一次；可能要十几秒，所以用 async 命令（不卡界面）。
#[tauri::command(async)]
fn check_update(app: tauri::AppHandle) -> Result<UpdateInfo, String> {
    // 默认直接问 GitHub API；开发/验收时可用 LIANGYIJIA_UPDATE_API 指到本地假数据（如 file:///C:/...）
    let api = std::env::var("LIANGYIJIA_UPDATE_API")
        .unwrap_or_else(|_| format!("https://api.github.com/repos/{UPDATE_REPO}/releases/latest"));
    let body = curl_text(&[
        "-sSL", "--max-time", "20",
        "-H", "User-Agent: LiangYiJia",
        "-H", "Accept: application/vnd.github+json",
        &api,
    ])?;
    let v: serde_json::Value = serde_json::from_str(&body)
        .map_err(|_| "更新源返回的不是合法 JSON".to_string())?;
    if let Some(msg) = v.get("message").and_then(|m| m.as_str()) {
        return Err(format!("更新源：{msg}"));
    }
    let tag = v.get("tag_name").and_then(|t| t.as_str()).unwrap_or("").to_string();
    if tag.is_empty() {
        return Err("更新源没有返回版本号".into());
    }
    let latest = tag.trim_start_matches('v').to_string();
    let current = app.package_info().version.to_string();

    // 先挑当前架构的包；万一某个版本只发了一个包，退一步挑任意 Windows zip
    let suffix = asset_suffix();
    let mut asset = String::new();
    let mut url = String::new();
    let mut size = 0u64;
    if let Some(list) = v.get("assets").and_then(|a| a.as_array()) {
        let name_of = |a: &serde_json::Value| -> String {
            a.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string()
        };
        let pick = list.iter().find(|a| name_of(a).ends_with(suffix))
            .or_else(|| list.iter().find(|a| { let n = name_of(a); n.contains("win") && n.ends_with(".zip") }));
        if let Some(a) = pick {
            asset = name_of(a);
            url = a.get("browser_download_url").and_then(|x| x.as_str()).unwrap_or("").to_string();
            size = a.get("size").and_then(|x| x.as_u64()).unwrap_or(0);
        }
    }

    Ok(UpdateInfo {
        has_update: version_gt(&latest, &current),
        current,
        latest,
        tag,
        page: v.get("html_url").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        asset,
        url,
        size,
        notes: v.get("body").and_then(|x| x.as_str()).unwrap_or("").to_string(),
    })
}

/// 是否已经有更新在下载（防止连点两次）。
static UPDATE_BUSY: AtomicBool = AtomicBool::new(false);
/// 下载好的更新包路径，install_update 用。
static UPDATE_FILE: Mutex<Option<std::path::PathBuf>> = Mutex::new(None);

fn update_dir() -> std::path::PathBuf {
    std::env::temp_dir().join("liangyijia-update")
}

/// 按「下载通道」顺序下载更新包：报错 / 卡住 12 秒 / 文件不完整 → 自动换下一个。
/// 这是耗时活儿，开线程跑；进度通过 update-progress 事件回报给设置窗口。
#[tauri::command]
fn download_update(app: tauri::AppHandle, url: String, size: u64) -> Result<(), String> {
    if url.trim().is_empty() {
        return Err("这个版本没有找到安装包".into());
    }
    if UPDATE_BUSY.swap(true, Ordering::SeqCst) {
        return Err("已经在下载了".into());
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let result = download_update_inner(&app, &url, size);
        UPDATE_BUSY.store(false, Ordering::SeqCst);
        match result {
            Ok((path, channel)) => {
                *UPDATE_FILE.lock().unwrap_or_else(|e| e.into_inner()) = Some(path);
                let _ = app.emit("update-progress", serde_json::json!({
                    "stage": "downloaded", "channel": channel,
                }));
            }
            Err(err) => {
                let _ = app.emit("update-progress", serde_json::json!({
                    "stage": "error", "error": err,
                }));
            }
        }
    });
    Ok(())
}

fn download_update_inner(
    app: &tauri::AppHandle,
    url: &str,
    size: u64,
) -> Result<(std::path::PathBuf, String), String> {
    let dir = update_dir();
    let _ = std::fs::create_dir_all(&dir);
    let zip = dir.join("update.zip");

    let channels: Vec<Channel> = with_settings(|s| s.channels.clone())
        .into_iter()
        .filter(|c| c.enabled)
        .collect();
    if channels.is_empty() {
        return Err("没有启用的下载通道".into());
    }

    let mut last_err = String::from("全部下载通道均失败");
    for ch in &channels {
        // 镜像 = 前缀 + 原始 GitHub 链接；直连不加前缀
        let cand = if ch.direct || ch.prefix.is_empty() {
            url.to_string()
        } else {
            format!("{}{}", ch.prefix, url)
        };
        let _ = std::fs::remove_file(&zip);
        let _ = app.emit("update-progress", serde_json::json!({
            "stage": "channel", "name": ch.name,
        }));
        log_line(&format!("update: try channel {} -> {}", ch.name, cand));

        let mut cmd = std::process::Command::new("curl.exe");
        cmd.args([
            "-sSL", "--fail",
            "--connect-timeout", "12",   // 连不上：12 秒就放弃
            "--speed-limit", "512", "--speed-time", "12", // 卡住（低于 512B/s 超过 12 秒）也放弃
            "--max-time", "600",
            "-o",
        ])
        .arg(&zip)
        .arg(&cand);
        hide_console(&mut cmd);

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                last_err = format!("无法运行 curl.exe：{e}");
                continue;
            }
        };

        let mut outcome: Option<Result<(), String>> = None;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let got = std::fs::metadata(&zip).map(|m| m.len()).unwrap_or(0);
                    if !status.success() {
                        let code = status.code().map(|c| c.to_string()).unwrap_or_else(|| "?".into());
                        outcome = Some(Err(format!("{} 下载失败（curl 退出码 {code}）", ch.name)));
                    } else if got == 0 {
                        outcome = Some(Err(format!("{} 返回了空文件", ch.name)));
                    } else if size > 0 && got != size {
                        outcome = Some(Err(format!("{} 文件不完整（{}/{} 字节）", ch.name, got, size)));
                    } else {
                        outcome = Some(Ok(()));
                    }
                    break;
                }
                Ok(None) => {
                    let got = std::fs::metadata(&zip).map(|m| m.len()).unwrap_or(0);
                    let _ = app.emit("update-progress", serde_json::json!({
                        "stage": "downloading", "name": ch.name, "got": got, "total": size,
                    }));
                    std::thread::sleep(Duration::from_millis(220));
                }
                Err(e) => {
                    outcome = Some(Err(format!("{} 进程异常：{e}", ch.name)));
                    break;
                }
            }
        }

        match outcome {
            Some(Ok(())) => {
                log_line(&format!("update: downloaded via {} ({size} bytes expected)", ch.name));
                return Ok((zip, ch.name.clone()));
            }
            Some(Err(e)) => {
                log_line(&format!("update: channel failed: {e}"));
                last_err = e.clone();
                let _ = app.emit("update-progress", serde_json::json!({
                    "stage": "channel-failed", "name": ch.name, "error": last_err,
                }));
            }
            None => {}
        }
    }
    Err(last_err)
}

/// PowerShell 单引号字符串转义：把 ' 写成 ''。
fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// 用下载好的 update.zip 替换正在运行的 exe，然后重启。
/// 做法：写一个 PowerShell 脚本到临时目录，等本进程退出后解压、覆盖、重新启动。
#[tauri::command]
fn install_update(app: tauri::AppHandle) -> Result<(), String> {
    let zip = UPDATE_FILE.lock().unwrap_or_else(|e| e.into_inner()).clone()
        .ok_or_else(|| "还没有下载好的更新包".to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = update_dir();
    let _ = std::fs::create_dir_all(&dir);
    let script = dir.join("install-update.ps1");
    let pid = std::process::id();

    // 注意：这里是 format! 的 raw string，花括号要写 {{ }}；脚本里路径走单引号。
    let ps = format!(
        r#"
$ErrorActionPreference = 'Continue'
# 等老进程退出（它锁着 exe，退出了才换得掉）
try {{ Wait-Process -Id {pid} -Timeout 30 -ErrorAction SilentlyContinue }} catch {{}}
Start-Sleep -Milliseconds 500
$zip = {zip}
$exe = {exe}
$dest = Join-Path $env:TEMP 'liangyijia-update-extract'
Remove-Item $dest -Recurse -Force -ErrorAction SilentlyContinue
Expand-Archive -LiteralPath $zip -DestinationPath $dest -Force
$new = Join-Path $dest 'liangyijia.exe'
for ($i = 0; $i -lt 20; $i++) {{
    try {{
        Copy-Item -LiteralPath $new -Destination $exe -Force -ErrorAction Stop
        break
    }} catch {{
        Start-Sleep -Milliseconds 500
    }}
}}
Start-Process -FilePath $exe
"#,
        pid = pid,
        zip = ps_quote(&zip.to_string_lossy()),
        exe = ps_quote(&exe.to_string_lossy()),
    );

    // Windows PowerShell 5.1 读带 BOM 的 UTF-8 才对中文路径不乱码
    let mut bytes = vec![0xEFu8, 0xBB, 0xBF];
    bytes.extend_from_slice(ps.as_bytes());
    std::fs::write(&script, bytes).map_err(|e| format!("写更新脚本失败：{e}"))?;

    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-WindowStyle", "Hidden", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script);
    hide_console(&mut cmd);
    cmd.spawn().map_err(|e| format!("启动更新脚本失败：{e}"))?;

    // 等脚本把回应送出去之后退出；脚本那边已经在等我们退出了
    let app2 = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        app2.exit(0);
    });
    Ok(())
}

/// 开发期开关：带环境变量 LIANGYIJIA_DEMO=1 启动时，前端会塞几张示例卡片。
#[tauri::command]
fn demo_mode() -> bool {
    std::env::var("LIANGYIJIA_DEMO").map(|v| v == "1").unwrap_or(false)
}

/// 前端写日志用。Windows 上开不了 DevTools，前端出问题时只能靠这条路把信息带出来。
#[tauri::command]
fn js_log(msg: String) {
    // 只有开了 LIANGYIJIA_DEBUG 才落盘：这些是排查用的逐次记录，
    // 正常使用不该往临时文件里不停追加（悬停每次变化都会写一条）。
    if debug_on() {
        log_line(&format!("js: {msg}"));
    }
}

#[tauri::command]
fn quit_app(app: tauri::AppHandle) {
    app.exit(0);
}

fn main() {
    // WebView2 会把打包进去的前端资源缓存到磁盘，改完界面重新编译后仍加载旧版本
    // （实测：exe 已经是新的、菜单都变了，但页面还是上一次的 JS）。资源本来就在 exe 里，
    // 关掉磁盘缓存既不会变慢，也不会再出现「改了没生效」这种假象。
    #[cfg(target_os = "windows")]
    std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "--disk-cache-size=1");

    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            set_click_through,
            set_hit_rects,
            js_log,
            copy_text,
            frontend_ready,
            keep_mode,
            always_mode,
            size_mode,
            peek_mode,
            demo_mode,
            quit_app,
            get_settings,
            update_settings,
            clear_line,
            app_info,
            check_update,
            download_update,
            install_update
        ])
        // 设置窗口点右上角关闭时藏起来而不是销毁：下次从托盘「设置…」直接再显示
        .on_window_event(|window, event| {
            if window.label() == "settings" {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .setup(|app| {
            load_settings();
            // 开机自启开着就顺手把注册表路径刷新一次（exe 挪了位置也不至于失效）
            if with_settings(|s| s.autostart) {
                set_autostart(true);
            }

            let window = app
                .get_webview_window("line")
                .expect("窗口 line 必须在 tauri.conf.json 里定义");

            // 铺满整块屏幕的顶端。
            // 注意：tauri.conf.json 里的 width/height 是「逻辑点」，在高 DPI 屏幕上会被
            // 系统再乘一次缩放系数（本机 200%，1440 点就变成 2880 物理像素），窗口因此比
            // 屏幕还宽，最右边几张卡片直接被推到屏幕外。所以这里必须按 monitor 的
            // 物理像素重新设一次尺寸。
            let current = window.current_monitor().ok().flatten();
            let primary = window.primary_monitor().ok().flatten();
            log_line(&format!(
                "start scale={:?} current={:?} primary={:?}",
                window.scale_factor(),
                current.as_ref().map(|m| (m.size(), m.position(), m.scale_factor())),
                primary.as_ref().map(|m| (m.size(), m.position(), m.scale_factor())),
            ));

            if let Some(monitor) = current.or(primary) {
                let scale = monitor.scale_factor();
                let size = monitor.size();
                let pos = monitor.position();
                let band = (WINDOW_HEIGHT * scale).round() as u32;
                let resized = window
                    .set_size(PhysicalSize::new(size.width, band))
                    .and_then(|_| window.set_position(PhysicalPosition::new(pos.x, pos.y)));
                WIN_ORIGIN_X.store(pos.x, Ordering::Relaxed);
                WIN_ORIGIN_Y.store(pos.y, Ordering::Relaxed);
                WIN_SCALE_BITS.store(scale.to_bits(), Ordering::Relaxed);
                log_line(&format!(
                    "applied size={}x{} pos={},{} err={:?}",
                    size.width, band, pos.x, pos.y, resized.err()
                ));
            } else {
                log_line("no monitor reported, keep config size");
            }

            #[cfg(target_os = "windows")]
            {
                if let Ok(h) = window.hwnd() {
                    HWND_RAW.store(h.0 as isize, Ordering::Relaxed);
                    platform::apply(platform::as_hwnd(h.0 as isize));
                    // 启动时先整窗穿透：这时线上往往没有卡片，不该挡住桌面的点击。
                    platform::set_click_through(platform::as_hwnd(h.0 as isize), true);
                }
            }

            // ---- 托盘：没有它这个应用只能进任务管理器才能退出 ----
            {
                use tauri::menu::{CheckMenuItem, Menu, MenuItem, Submenu};
                use tauri::tray::TrayIconBuilder;

                let show = MenuItem::with_id(app, "show", "显示 / 隐藏", true, None::<&str>)?;
                let settings_item = MenuItem::with_id(app, "settings", "设置…", true, None::<&str>)?;

                // 保留张数：超出就自动把最老的那张掉下去（界面层的掉落动画早就有）。
                let cur_keep = with_settings(|s| s.keep);
                let k0 = CheckMenuItem::with_id(app, "keep0", "一屏（默认）", true, cur_keep == 0, None::<&str>)?;
                let k25 = CheckMenuItem::with_id(app, "keep25", "保留 25 张", true, cur_keep == 25, None::<&str>)?;
                let k50 = CheckMenuItem::with_id(app, "keep50", "保留 50 张", true, cur_keep == 50, None::<&str>)?;
                let k100 = CheckMenuItem::with_id(app, "keep100", "保留 100 张", true, cur_keep == 100, None::<&str>)?;
                let keep_sub = Submenu::with_items(app, "保留张数", true, &[&k0, &k25, &k50, &k100])?;

                // 卡片尺寸：小 / 中 / 大（对齐 macOS 版菜单里的「尺寸」）
                let cur_size = with_settings(|s| s.size.clone());
                let sz_small = CheckMenuItem::with_id(app, "size-small", "小", true, cur_size == "small", None::<&str>)?;
                let sz_medium = CheckMenuItem::with_id(app, "size-medium", "中", true, cur_size == "medium", None::<&str>)?;
                let sz_large = CheckMenuItem::with_id(app, "size-large", "大", true, cur_size == "large", None::<&str>)?;
                let size_sub = Submenu::with_items(app, "卡片大小", true, &[&sz_small, &sz_medium, &sz_large])?;

                // 勾选项：勾上 = 线常驻不收；不勾 = 只有复制内容时才出现
                let always = CheckMenuItem::with_id(
                    app,
                    "always",
                    "一直显示",
                    true,
                    with_settings(|s| s.always),
                    None::<&str>,
                )?;
                let quit = MenuItem::with_id(app, "quit", "退出晾衣架", true, None::<&str>)?;
                let menu = Menu::with_items(app, &[&show, &settings_item, &keep_sub, &size_sub, &always, &quit])?;

                // 存起来：设置窗口里改了设置之后，notify_settings_changed 要同步托盘菜单的勾
                let handles = TrayHandles {
                    always: always.clone(),
                    keep: vec![k0, k25, k50, k100],
                    size: vec![sz_small, sz_medium, sz_large],
                };
                app.manage(handles);

                let mut builder = TrayIconBuilder::with_id("main")
                    .tooltip("晾衣架")
                    .menu(&menu)
                    .show_menu_on_left_click(true)
                    .on_menu_event(|app, event| match event.id.as_ref() {
                        "quit" => app.exit(0),
                        "show" => {
                            if let Some(w) = app.get_webview_window("line") {
                                let visible = w.is_visible().unwrap_or(true);
                                if visible { let _ = w.hide(); } else { let _ = w.show(); }
                            }
                        }
                        "settings" => open_settings_window(app),
                        "keep0" | "keep25" | "keep50" | "keep100" => {
                            let value = match event.id.as_ref() {
                                "keep0" => 0u32,
                                "keep25" => 25,
                                "keep50" => 50,
                                _ => 100,
                            };
                            set_settings(app, |s| s.keep = value);
                        }
                        "always" => {
                            set_settings(app, |s| s.always = !s.always);
                        }
                        "size-small" | "size-medium" | "size-large" => {
                            let value = match event.id.as_ref() {
                                "size-small" => "small",
                                "size-medium" => "medium",
                                _ => "large",
                            };
                            set_settings(app, |s| s.size = value.to_string());
                        }
                        _ => {}
                    });

                if let Some(icon) = app.default_window_icon() {
                    builder = builder.icon(icon.clone());
                }
                if let Err(e) = builder.build(app) {
                    log_line(&format!("tray build failed: {e}"));
                }
            }

            spawn_cursor_watcher(app.handle().clone());
            spawn_clipboard_watcher(app.handle().clone());
            #[cfg(target_os = "windows")]
            spawn_hotkey(app.handle().clone());

            // 测试用：带 LIANGYIJIA_OPEN_SETTINGS=1 启动时自动打开设置窗口（截图验收）
            if std::env::var("LIANGYIJIA_OPEN_SETTINGS").map(|v| v == "1").unwrap_or(false) {
                open_settings_window(app.handle());
                // 诊断：设置窗口到底加载的是什么地址；2.5 秒后让页面自己报一下活着没有
                if let Some(w) = app.get_webview_window("settings") {
                    log_line(&format!("settings url={:?} visible={:?}", w.url(), w.is_visible()));
                    let w2 = w.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(2500));
                        let _ = w2.eval(
                            "try{window.__TAURI__.core.invoke('js_log',{msg:'settings alive '+location.href+' title='+document.title})}catch(e){window.__TAURI__.core.invoke('js_log',{msg:'settings evAL err '+e})}"
                        );
                    });
                }
            }

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("启动失败：Tauri 运行时出错");
}

/// 打开设置窗口。窗口在 tauri.conf.json 里预先建好（visible: false），
/// 这里只负责 show / 聚焦；关闭时 on_window_event 里拦下来改成 hide，不销毁。
fn open_settings_window(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("settings") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// 全局快捷键：Ctrl+Alt+T 显示 / 隐藏线（macOS 版默认是 ⌃⌥T）。
/// Win32 RegisterHotKey 注册在一条独立线程的 message loop 上，不需要管理员权限、
/// 也不需要辅助功能授权。
#[cfg(target_os = "windows")]
fn spawn_hotkey(app: tauri::AppHandle) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::RegisterHotKey;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};

    std::thread::spawn(move || unsafe {
        // MOD_ALT(0x0001) | MOD_CONTROL(0x0002) + 'T'(0x54)
        if RegisterHotKey(std::ptr::null_mut(), 1, 0x0001 | 0x0002, 0x54) == 0 {
            log_line("hotkey: RegisterHotKey failed (Ctrl+Alt+T already taken?)");
            return;
        }
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if msg.message == WM_HOTKEY {
                let _ = app.emit_to("line", "toggle-line", ());
            }
        }
    });
}

/// user32.MessageBeep：系统提示音。windows-sys 这个版本没导出它，直接声明一下
/// （user32 本来就被其它 Win32 调用链着，不需要额外加依赖）。
#[cfg(target_os = "windows")]
extern "system" {
    fn MessageBeep(u_type: u32) -> i32;
}

/// 挂上新内容时响一下。设置里「挂上新内容时播放提示音」关掉就不响。
fn hang_sound() {
    if !with_settings(|s| s.sound) {
        return;
    }
    #[cfg(target_os = "windows")]
    unsafe {
        // MB_ICONASTERISK：系统「星号」提示音，比默认蜂鸣声柔和
        MessageBeep(0x0000_0040);
    }
}

/// 光标线程：每 45ms 取一次系统光标位置，换算成窗口内 CSS 坐标后与卡片矩形比对，
/// 在「压在某张卡上」和「压在空白处」之间切换窗口的点击穿透。
///
/// 为什么必须由原生侧轮询：窗口整窗穿透时收不到 mousemove，前端无从知道指针在哪，
/// 只能反过来由系统光标位置去判断。macOS 版用的是同一个思路（NSEvent.mouseLocation）。
fn spawn_cursor_watcher(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        let mut last: Option<bool> = None;
        let mut last_log = std::time::Instant::now();
        let mut last_down = false;
        let mut last_rdown = false;
        let mut last_pos: Option<(f64, f64)> = None;
        let mut last_emit = std::time::Instant::now();
        loop {
            // 16ms ≈ 60Hz：既够跟手，也能采到一次正常速度的点击（按住通常 40ms 以上）
            std::thread::sleep(Duration::from_millis(16));

            let Some(window) = app.get_webview_window("line") else { continue };

            #[cfg(target_os = "windows")]
            {
                let raw = HWND_RAW.load(Ordering::Relaxed);
                if raw == 0 {
                    continue;
                }
                let (cx, cy) = platform::cursor_pos();
                let scale = f64::from_bits(WIN_SCALE_BITS.load(Ordering::Relaxed));
                let scale = if scale > 0.0 { scale } else { 1.0 };
                let ox = WIN_ORIGIN_X.load(Ordering::Relaxed);
                let oy = WIN_ORIGIN_Y.load(Ordering::Relaxed);
                let (lx, ly) = ((cx - ox) as f64 / scale, (cy - oy) as f64 / scale);

                // 命中的是「卡片外接矩形」，稍放宽一点
                let on_card = {
                    let rects = HIT_RECTS.lock().map(|g| g.clone()).unwrap_or_default();
                    rects.iter().any(|r| {
                        lx >= r[0] - HIT_SLOP
                            && lx <= r[0] + r[2] + HIT_SLOP
                            && ly >= r[1] - HIT_SLOP
                            && ly <= r[1] + r[3] + HIT_SLOP
                    })
                };

                // 右键按下沿：钉住 / 取消钉住
                let rdown = platform::right_button_down();
                if rdown && !last_rdown && on_card {
                    let _ = app.emit("card-right-click", (lx, ly));
                }
                last_rdown = rdown;

                // 左键按下沿：从「没按」变成「按下」的那一刻，且指针在卡片上
                let down = platform::left_button_down();
                if down && !last_down && on_card {
                    if debug_on() {
                        log_line(&format!("button down at ({lx:.0},{ly:.0})"));
                    }
                    let _ = app.emit("card-click", (lx, ly));
                }
                last_down = down;

                // 只有状态真的变了才动窗口样式，避免每帧都 SetWindowLongPtr
                if last != Some(on_card) {
                    last = Some(on_card);
                    platform::set_click_through(
                        platform::as_hwnd(raw),
                        !on_card,
                    );
                    CLICK_THROUGH.store(!on_card, Ordering::Relaxed);
                }

                // 前端要用指针位置做悬停放大和「叉号」提示。
                // 只有位置真的动了（或命中状态翻转）才发，否则每秒 60 次 IPC 会把循环拖慢。
                let moved = last_pos.map_or(true, |(px, py)| (px - lx).abs() >= 1.0 || (py - ly).abs() >= 1.0);
                // 心跳：鼠标长时间不动时也每 500ms 发一次。
                // 一是页面注册监听可能晚于第一次事件（实测踩过，之后就再也收不到），
                // 二是前端要按「指针是否停在热区」每帧决定放不放下线，得有个新鲜的位置。
                let beat = last_emit.elapsed() >= Duration::from_millis(500);
                if moved || last != Some(on_card) || beat {
                    last_emit = std::time::Instant::now();
                    last_pos = Some((lx, ly));
                    let _ = app.emit("cursor", (lx, ly, on_card));
                }

                // 每秒打一行诊断，排查「指针在卡上但前端没反应」这类问题
                if debug_on() && last_log.elapsed().as_secs() >= 1 {
                    last_log = std::time::Instant::now();
                    let n = HIT_RECTS.lock().map(|g| g.len()).unwrap_or(0);
                    log_line(&format!(
                        "cursor raw=({cx},{cy}) origin=({ox},{oy}) scale={scale:.2} css=({lx:.0},{ly:.0}) rects={n} on_card={on_card}",
                    ));
                }
            }

            #[cfg(not(target_os = "windows"))]
            {
                let _ = (window, &last);
            }
        }
    });
}

/// 剪贴板指纹：FNV-1a，够快，只用来判断「变了没有」。
fn fnv(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h
}

fn looks_like_url(s: &str) -> bool {
    let t = s.trim();
    !t.contains('\n')
        && t.len() < 2048
        && (t.starts_with("http://") || t.starts_with("https://"))
}

/// 剪贴板线程：每 600ms 看一次。
/// 顺序是先文字后图片：系统里图片通常没有文字伴随，而复制网页内容时文字优先。
fn spawn_clipboard_watcher(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        use base64::Engine;

        let mut clipboard = match arboard::Clipboard::new() {
            Ok(c) => c,
            Err(e) => {
                log_line(&format!("clipboard unavailable: {e}"));
                return;
            }
        };

        loop {
            std::thread::sleep(Duration::from_millis(600));

            // 前端还没准备好就先不读：读了会把指纹推上去，那条内容就再也不会被投递。
            if !FRONTEND_READY.load(Ordering::Relaxed) {
                continue;
            }

            // ---- 文字 / 链接 ----
            if let Ok(text) = clipboard.get_text() {
                let text = text.trim_end_matches(['\r', '\n']).to_string();
                if !text.trim().is_empty() {
                    let h = fnv(text.as_bytes());
                    if h != CLIP_HASH.load(Ordering::Relaxed) {
                        CLIP_HASH.store(h, Ordering::Relaxed);
                        let payload = if looks_like_url(&text) {
                            serde_json::json!({ "kind": "link", "url": text })
                        } else {
                            serde_json::json!({ "kind": "text", "text": text })
                        };
                        let _ = app.emit("clip", payload);
                        hang_sound();
                    }
                    continue;
                }
            }

            // ---- 图片 ----
            if let Ok(img) = clipboard.get_image() {
                let raw = img.bytes.into_owned();
                let h = fnv(&raw);
                if h != CLIP_HASH.load(Ordering::Relaxed) {
                    CLIP_HASH.store(h, Ordering::Relaxed);
                    if let Some(png_bytes) = encode_png(img.width, img.height, &raw) {
                        let b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
                        let payload = serde_json::json!({
                            "kind": "image",
                            "data": format!("data:image/png;base64,{b64}"),
                            "w": img.width,
                            "h": img.height,
                        });
                        let _ = app.emit("clip", payload);
                        hang_sound();
                    }
                }
            }
        }
    });
}

/// 把 arboard 给的 RGBA 原始像素编码成 PNG。体积比 data URL 里塞原始像素小得多。
fn encode_png(w: usize, h: usize, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, w as u32, h as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    Some(out)
}
