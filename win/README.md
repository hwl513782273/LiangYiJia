# 晾衣架 · Windows 版

macOS 版的 Windows 重写。**已经是可以跑起来、能挂东西的版本**，但离 macOS 版的功能完整度还有距离。

> **1.2.0 起的改动**：新增设置窗口（托盘「设置…」）与内置更新源（检查更新 + 下载通道 + 下载安装重启）；
> 顶部唤醒区改成和 macOS 同规矩的「顶部中间三分之一、高 44 CSS」窄带；补上卡片大小 / 提示音 / 开机自启 / 全局快捷键 Ctrl+Alt+T。

技术路线是 **Tauri 2**（Rust 外壳 + WebView2 界面）：安装包小、以后能顺带出 Linux、系统能力有现成插件。
界面用 HTML Canvas 逐帧自绘，几何与物理参数照抄 macOS 版，换系统不该觉得「变了个东西」。

---

## 已实现并在 Windows 上实测

测试环境：Windows 11 ARM64（build 22631）虚拟机，2886×1850 @200% 缩放。

| 能力 | 状态 | 实测证据 |
|---|---|---|
| 逐像素透明（无黑底/白底方块） | ✅ | 壁纸与桌面图标透过带子可见 |
| 永远置顶 | ✅ | 最大化的记事本被压在下面，卡片与投影照常绘制 |
| 不抢焦点 / 不进 Alt-Tab | ✅ | `WS_EX_NOACTIVATE` + `WS_EX_TOOLWINDOW` |
| 整窗点击穿透，仅指针在卡片上时取消 | ✅ | 隔带子双击桌面「回收站」→ 回收站窗口被打开 |
| 剪贴板文字 → 文字卡 | ✅ | 复制 `clipboard test 23:06:35` → 卡片上显示同样内容 + 字数 |
| 剪贴板链接 → 链接卡 | ✅ | 标题暂用域名（macOS 版会抓网页标题） |
| 剪贴板图片 → 图片卡 | ✅ 代码已接 | 未单独截图验收 |
| 悬停放大看全文 | ✅ | 被截断的卡（页脚「已截断 · 点开看全文」）悬停后弹出放大卡，全文 56 字完整显示 |
| 悬停出删除叉号 | ✅ | 悬停后左上角出现叉号 |
| 点卡片把原文复制回剪贴板，并**挪到最新一头** | ✅ | 两张卡时点左边那张，剪贴板由 `BBB…` 变成 `AAA…`；node 单测：7 张点第一张 → 顺序 `2 3 4 5 6 7 1`（钉住的拒绝挪动） |
| **钉住**（点夹子）= 固定在最前面、永不自动删 | ✅ | 钉住后灌 20 条把容量撑爆：最左边那张 `item 6` 仍在原位，其余已刷到 26~32 |
| 钉住的卡片照样能悬停 / 放大 / 点叉号 | ✅ | 日志 `js: pin p13 -> kept=true` 后悬停卡身 `js: hover id=p13 hit=true`（修掉了「点不到、像死了一样」） |
| **满线自动清理（看得见）**：最老那张换到最前面那一格，然后掉下去 | ✅ | 日志 `drop p1 idx=19 rect=125,27`（p1 是第一条内容，被换到可见的第 19 位再掉）；逐帧拍到 `numbered item 23` 脱钩斜着下落 |
| 全部设置存盘 | ✅ | 写在 `%APPDATA%\liangyijia\settings.json`（旧的 settings.txt 启动时自动迁移）；实测点开关后文件里 `"always": true` |
| 深浅主题跟随系统 | ✅ | 之前写死深色，现在读 `prefers-color-scheme`，系统是浅色卡片就是白的 |
| 只有复制时显示（默认） | ✅ | 启动时线收起；复制内容后滑下来；3.2 秒无交互自动收回（日志 `hide: idle=3202ms`） |
| 顶部唤醒条带（和 macOS 同规矩：顶部中间三分之一、高 44 CSS，停 0.25 秒才放下） | ✅ | 像素对比：中央 y=100 CSS（旧的 234 区域里）不唤醒；中央 y=20 CSS 唤醒；左上角 y=20 CSS 不唤醒；移出后 3.2 秒收回 |
| 一直显示（托盘开关） | ✅ | 托盘勾选后指针移开 5.5 秒线仍在 |
| 点叉号删除卡片 | ✅ | 点击后 `rects` 4→3，卡片消失 |
| 托盘图标 + 菜单（显示/隐藏、退出） | ✅ | 任务栏通知区可见衣架图标 |
| 绳子 / 夹子 / 卡片 / 落位摆动 / 风 | ✅ | 与 macOS 版同一套公式 |
| 文字卡 / 链接卡渲染、深浅主题 | ✅ | |
| **设置窗口**（托盘「设置…」） | ✅ | 一直显示 / 复制后显示多久（1～5 秒）/ 保留张数（一屏·25·50·100）/ 卡片大小（小·中·大）/ 提示音 / 开机自启 / 全局快捷键说明 / 清空线上全部 / 更新 / 下载通道 |
| **卡片大小 小 / 中 / 大**（设置窗口与托盘「卡片大小」） | ✅ | 改完立刻按 `Size.x` 重算版式（小 0.8 / 中 1 / 大 1.35） |
| **直接点卡片开关能改设置**（设置窗口是普通窗口） | ✅ | 点「一直显示」→ settings.json `always: true`；点「开机自动启动」→ Run 键写入 `LiangYijia = <exe 路径>` |
| **开机自启**（HKCU Run 项） | ✅ | `reg query …\Run /v LiangYiJia` 读出 `C:\work\liangyijia\src-tauri\target\release\liangyijia.exe` |
| **全局快捷键 Ctrl+Alt+T** 显示 / 隐藏线 | ✅ | 发按键前后顶部像素差 69189 / 2794 列（收起），再按一次恢复（69104 / 2794 列） |
| 挂上新内容提示音（MessageBeep，可在设置关） | ✅ 代码已接 | 未见耳朵验收（虚拟机音频），设置里默认开 |
| **检查更新**（更新源固定 `github.com/hwl513782273/LiangYiJia`） | ✅ | 真实 API：本机 1.2.0 vs 仓库最新 v1.1.1 → 显示「已是最新版本（1.1.1）。」 |
| **下载并安装**：按下载通道顺序尝试，报错 / 卡住 12 秒 / 大小不符自动换下一个 | ✅ | 测试用假源（v9.9.9 指向真 v1.1.1 arm64 包）：ghfast.top 下载 1425509 字节、大小校验通过 → 解压替换 exe → 自动重启（PID 105…、exe 变成 1.1.1） |
| 下载通道管理（顺序、启停、加自定义镜像、删自定义、至少留一个启用） | ✅ | 默认：ghfast.top → gh-proxy.com → ghproxy.net → GitHub 直连（与设计截图一致） |
| **复制后显示多久 1～5 秒**（没开一直显示时，复制后线停留几秒收回） | ✅ | `settings.json` peek=1 → `js: hide: idle=1178ms`；peek=5 → `js: hide: idle=5014ms`；默认 3 |
| 下载进度显示 **百分比 · 速度 · 已下/总量** | ✅ | 例：`正在通过 ghfast.top 下载… 82% · 1.2 MB/s · 1.12 / 1.36 MB` |

## 还没做

- **截图文件夹监听**：`Win+PrtSc` 存到「图片\屏幕截图」、`Win+Shift+S` 只进剪贴板，需要盯着多个来源
- **多屏与 DPI 切换**：目前只取主屏；副屏不同缩放还没处理
- **保留数 / 滚轮回看**：保留张数已经能在托盘和设置窗口里设；**滚轮回看仍收不到**（窗口不激活收不到 wheel）
- **悬停按 Delete 删除**：窗口 `WS_EX_NOACTIVATE`，键盘事件进不来，现在只能点叉号
- **NSIS 安装包**：这台 ARM64 Windows 上跑不出来 —— Tauri 缓存里的 `makensis.exe`（2.5KB 那个）
  是个启动器，起不来（`error 0x2`）；换成真正的 `NSIS\Bin\makensis.exe` 又缺依赖 DLL
  （退出码 `0xC0000135`）。所以现在发的是「免安装 exe + install.cmd」方案（见 `dist/`）。
- **网页标题抓取**：链接卡现在显示域名，不是真实标题
- **钉住状态不持久化**：钉住只在本次运行有效（macOS 版会存）
- **滚轮回看**：窗口不激活收不到 wheel，25/50/100 张里靠左的部分看不到，只能等它被删

## 1.2.0：唤醒条带、设置窗口、内置更新源

### 顶部唤醒条带（改小）
- **旧的**：指针 y ≤ `panelHeight + 24`（≈234 CSS）、整屏宽就算贴顶 —— 划过上半屏就掉线，太容易误触发。
- **现在**（对齐 macOS 的 revealBand）：**屏幕顶部中间三分之一、高 44 CSS** 的窄带；
  指针在里面**停够 0.25 秒**才放下线。已经放下以后保持区域不变（从屏幕顶到带子底边）；
  用快捷键藏线时若指针还在带带里，要离开条带才重新算（`wakeHeld`，与 macOS 的 menuBarSuppressed 对应）。
- 常量在 `ui/src/app.js`：`WAKE_BAND_H = 44`、`WAKE_DELAY = 250`。

### 设置窗口
- 托盘菜单「设置…」打开；窗口在 `tauri.conf.json` 里预先建好（`visible:false`），关闭时拦下来改成隐藏、不销毁。
- 页面 `ui/settings.html` + `ui/src/settings.{css,js}`。
- 内容：**显示**（一直显示、复制后显示多久 1～5 秒、保留张数、卡片大小、提示音、开机自启、快捷键说明）、
  **操作**（清空线上的全部）、**更新**（当前版本 + 架构 + 更新源 + 检查更新 + 下载并安装 + 进度条）、
  **下载通道（顺序即优先级）**。
- Rust 侧设置统一存 `settings.json`（字段：`keep` / `always` / `size` / `sound` / `autostart` / `peek` / `channels`）。
  `peek` = 没开「一直显示」时复制后线停留的秒数（1～5，默认 3）。
  设置窗口与托盘改的是同一份 state；`notify_settings_changed` 拿改前改后对比，把变化推给 line 窗口并把托盘勾选同步。

### 内置更新源与下载通道
- 更新源：`https://api.github.com/repos/hwl513782273/LiangYiJia/releases/latest`（固定指向我们自己的仓库）。
  按当前 exe 的编译架构挑包：arm64 → `*-win-arm64.zip`、x64 → `*-win-x64.zip`（兜底挑含 `win` 的 zip）。
- 下载走 `curl.exe`（Windows 自带），每个通道 `--connect-timeout 12 --speed-limit 512 --speed-time 12 --max-time 600`：
  **连不上 12 秒 / 速率卡住 12 秒 / 退出码非 0 / 文件字节数与 release 里写的不一样 → 换下一个通道**。
- 默认通道（和界面上那四条一致，顺序即优先级）：
  1. `ghfast.top`（前缀 `https://ghfast.top/`）
  2. `gh-proxy.com`（`https://gh-proxy.com/`）
  3. `ghproxy.net`（`https://ghproxy.net/`）
  4. `GitHub 直连`（不加前缀）
- 内置通道只能停用不能删；自定义镜像可删；**至少保留一个启用**（Rust 侧和前端都拦）。
- 安装：下载完成（`update.zip` 落在 `%TEMP%\liangyijia-update\`）→ 写 `install-update.ps1` →
  等本进程退出 → `Expand-Archive` → 复制 `liangyijia.exe` 覆盖当前 exe → `Start-Process` 重新拉起。
- 测试覆盖项（环境变量）：`LIANGYIJIA_UPDATE_API` 可把更新源指到本地（`file:///...json`）用假 release 验收；
  `LIANGYIJIA_OPEN_SETTINGS=1` 启动时自动打开设置窗口。

## 满线清理的规矩（Windows 和 macOS 不一样）

**Windows：换位掉落，线不动。**

每进来一条新内容、超出保留张数时，把**最老那张换到「屏幕最前面那一格」**，
然后在那儿掉下去。这一格指的是最左边那张 —— **包括已经贴边淡出、快看不见的那张**
（它本来就在往外走，让它掉最自然）；钉住的那几张不算。两件事同时成立：

- 掉下去的确实是**最老的内容**（语义对）；
- 动画演在**眼前**（不用为了看它掉把整条线滑几千像素再滑回来）。

换位是同一帧内完成的，画面上看到的就是「最前面那张掉下去、后面补位、新内容从右边进来」。
钉住的卡片永远不参与，点夹子可以钉住 / 取消钉住。

**macOS：保留原来的「滑到最老一头再滑回」**。那边能滑动回看，把屏幕最前面那张清掉
等于提前扔掉还能翻到的旧内容；Windows 收不到滚轮（窗口不抢焦点），屏幕外的卡片本来
也摸不到，所以才改成换位。

## 构建

需要 Node 18+ / Rust stable / VS Build Tools（C++ + Windows SDK）/ WebView2 运行时（Win11 自带）。

```bash
cd win
npm install
npx tauri icon app-icon.png      # 只在首次或换图标时跑
npx tauri build --no-bundle      # 产物：src-tauri/target/release/liangyijia.exe
```

出安装包（macOS / Windows 各一份，都放在仓库根的 `dist/`）：

```bash
scripts/build-app.sh release      # 编 build/晾衣架.app（默认 arm64 + x86_64）
scripts/make-dmg.sh 1.0.0         # 打成 dist/12-LiangYiJia-1.0.0-universal.dmg
```

Windows 那边是「免安装 exe + `install.cmd`」打包成 zip（NSIS 安装器在这台 ARM64 虚拟机上编不出来，原因见下面「还没做」）。

要 **x64** 的 exe（本机是 ARM64 的 Windows，需要交叉编译）：

```powershell
rustup target add x86_64-pc-windows-msvc
npx tauri build --no-bundle --target x86_64-pc-windows-msvc
# 产物：src-tauri\target\x86_64-pc-windows-msvc\release\liangyijia.exe
```

前提是 MSVC 里有 x64 的库（`VC\Tools\MSVC\*\lib\x64`）—— 本机 VM 里是有的。
实测这份 x64 exe 在 ARM64 Windows 上通过模拟也能正常跑（绳子 / 卡片 / 透明底都正常）。

只想看界面、不编 Rust（在任意系统上）：

```bash
cd win/ui && python3 -m http.server 8765    # 浏览器打开 index.html
```

调试参数（浏览器用）：`?settle=3` 先快进 3 秒摆稳、`?freeze=1` 只画一帧（无头截图必用）、
`?demo=overflow` 复现超限清理、`?debug=1` 显示读数。

环境变量（原生用）：`LIANGYIJIA_DEMO=1` 塞示例卡片、`LIANGYIJIA_DEBUG=1` 输出光标与按键诊断日志到
`%TEMP%\liangyijia.log`、`LIANGYIJIA_OPEN_SETTINGS=1` 启动即打开设置窗口、
`LIANGYIJIA_UPDATE_API=…` 把更新源覆盖成本地假 release（验收用）。

## 结构

```
win/
├── ui/                     前端（纯 HTML/Canvas，不依赖 Windows）
│   ├── index.html          线上的界面
│   ├── settings.html       设置窗口（1.2.0）
│   └── src/{app,line,draw,layout,spring,textcard}.js + style.css
│       settings.js + settings.css          设置窗口交互与样式
└── src-tauri/              Rust 外壳
    ├── src/main.rs         窗口样式、光标轮询、剪贴板、托盘、设置、更新、热键
    ├── tauri.conf.json     line（透明/置顶/无边框）+ settings（隐藏、点击托盘才显示）
    └── capabilities/       前端权限（只开核心集，line + settings 两个窗口）
```

## 三个平台限制

0. **点卡片上的三个位置**：夹子（顶端中间）= 钉住 / 取消钉住；左上角叉号 = 删除；卡片其它位置 = 复制回剪贴板，**并把这张挪到最新一头**（刚复制过的东西算「刚用过」，不该还赖在最老的位置等被清掉；钉住的、拿在手上的不挪）。

1. **磨砂玻璃做不到**。macOS 卡片背面能透出并模糊桌面；Windows 只有「整窗模糊」或「不模糊」，
   整窗模糊会把带子空白处也糊成一条毛玻璃横条，更难看。现在用半透明白底 + 上亮下暗描边近似。
2. **点击不能靠 DOM**。窗口带 `WS_EX_NOACTIVATE`，点击不会激活它，WebView2 因此收不到 `click`
   （实测一次都没触发）。所以鼠标左键由 Rust 以 60Hz 轮询 `GetAsyncKeyState`，命中卡片时发
   `card-click` 给前端。轮询间隔不能再放大，否则短促点击会漏采。
3. **窗口尺寸必须按物理像素设**。`tauri.conf.json` 里的 `width/height` 是逻辑点，200% 缩放下
   会被系统再乘一次，窗口比屏幕还宽，右边的卡片直接被推到屏幕外。`main.rs` 里按
   `monitor.size()`（物理像素）重新设了一次。

## 踩过的坑（写在这儿省得下次重踩）

- **`prlctl` 在包装脚本里调 `/bin/ps`**，受限环境下直接 `Operation not permitted`。绕过办法是直接执行
  `/Applications/Parallels Desktop.app/Contents/MacOS/prlctl`（真二进制，不是 `/usr/local/bin` 那个包装脚本）。
- **`prlctl exec` 跑在 Session 0**，那里启动的窗口在桌面上看不见。要真机验收必须用计划任务
  （`LogonType=InteractiveToken`，`schtasks /create /xml`）把程序拉进用户会话。
- **截图与鼠标脚本必须 DPI 感知**。DPI-unaware 进程在 200% 缩放下只截到屏幕左上角四分之一，
  `SetCursorPos` 的坐标也会被再乘一次缩放系数。
- **PowerShell 5.1 按 ANSI 读没有 BOM 的 .ps1**。脚本里写中文会破坏语法（变量名被吃、路径乱码），
  脚本一律纯 ASCII，中文只放在数据里。
- **crates.io 直连很慢**（卡在 `Updating crates.io index` 十几分钟），换 rsproxy 稀疏镜像后几秒完成。
- **正在运行的 exe 无法覆盖**，重建前必须先 `taskkill`，否则 `os error 5`。
- **验收脚本里的点击要按住久一点**。应用是按 16ms 轮询 `GetAsyncKeyState` 取「按下沿」的；
  x64 版跑在 ARM64 Windows 的模拟层上时轮询会变慢，脚本用 `mouse_event` 按下 60ms 就松开的写法会被漏采
  （表现为只触发悬停、不触发点击）。按住 200ms 以上就稳。真机上人手点击不受影响。
- **命中测试必须和绘制顺序一致**。钉住的卡片画在最上层，`hitTest` 却按数组顺序返回第一张命中的，
  结果点在钉住的卡上命中的是它下面那张普通卡 —— 钉住的卡怎么点都没反应（看起来像"死了"）。
  现在先问钉住的、再问普通的。
- **几千像素的滑动不能靠横向弹簧跟**。清理时要滑到最老一头（25 张约 3300px），而卡片横向位置是弹簧
  跟动画的，0.42 秒后弹簧还没追上：实测那一刻卡片还在 `x=-299`（屏幕外），掉落动画等于演给空气看。
  清理期间改成「位置直接跟着滑动动画走」（`scrollTo(..., snap=true)`），滑到哪儿卡片就在哪儿。
- **截图连拍要算好单帧耗时**。`CopyFromScreen` + 存 PNG 在虚拟机里一张要 0.3~1 秒，别看代码里写
  `Start-Sleep 70ms` 就以为拍到了；把区域收小、改存 JPEG、并在每帧记一次耗时，才知道有没有覆盖到动画。
