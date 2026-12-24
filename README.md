# 大肥鱼 · 独立桌面版

基于 [PC2005-cloud/dsh-pet](https://github.com/PC2005-cloud/dsh-pet) 改造的 Windows / Linux 独立桌面宠物与快捷 AI 助手。完整保留原项目全部 **106 段透明动画**（文件哈希与上游一致），无需依赖 DSH、Node 或常驻 Electron 运行时即可流畅陪伴。

---

## 核心特性

- **原生透明桌宠（Rust 混合架构）**：单进程轻量运行，纯 Rust VP9+Alpha 解码与内置字体渲染，Windows 采用 `UpdateLayeredWindow`、Linux 采用 X11 32-bit ARGB 实现每像素透明与动态点击穿透，低内存、低占用。
- **106 段原版动画与物理交互**：支持拖拽、弹簧跟手、甩抛回弹（单屏 / 跨屏可选）、待机/转向/移动/随机动作频率分配、人物占屏比例上限，以及完整的休息/唤醒模式。
- **多供应商 AI 管理**：原生支持多个 OpenAI 兼容服务商（内置 DeepSeek、OpenAI、OpenRouter、硅基流动、Ollama 本地等一键模板），自动发现 `/models` 目录、测试连接，密钥仅保存在本机 `0600` 配置文件中，不回显明文。
- **零闪烁快捷问答浮窗**：全局快捷键随时在鼠标所在屏幕居中唤起（默认 `Ctrl+Alt+空格`，支持设置页按键录制与冲突保护）；支持问答、翻译、总结、解释、桌宠聊天五种模式，SSE 流式输出、离线 Markdown / 代码高亮 / LaTeX 公式渲染、代码块与整条回答一键复制。
- **快捷问答聊天历史**：自动持久化保存最近 N 次快捷问答对话（默认 `20` 次，可在设置页自定义 `0`–`100` 次，下调立即裁剪、设为 `0` 关闭记录），随时在标题栏打开历史面板查看、恢复继续追问、删除或清空。
- **数据完全兼容**：Rust 原生混合版与 Electron 1.3.2 共享同一用户数据目录与配置结构，无缝迁移无痛升级。

---

## 安装与运行

### 方式一：下载预编译发行包（推荐，Rust 原生混合版，零 Electron）

前往 GitHub Releases 下载对应平台的 `amd64` 产物（附带 `SHA256SUMS.txt` 校验文件）：

- **Windows 10 / 11（amd64 便携包）**：下载 `dafeiyu-desktop-rust_<version>_win-x64-portable.zip` 解压后，保持 `dafeiyu.exe`、`WebView2Loader.dll` 与 `assets/` 同级：
  ```powershell
  .\dafeiyu.exe            # 启动桌宠（常驻系统托盘）
  .\dafeiyu.exe --settings # 启动并直接打开设置页
  .\dafeiyu.exe --check    # 自检动画资源与运行环境
  ```
- **Linux（Debian / Ubuntu amd64 `.deb`）**：下载 `dafeiyu-desktop-rust_<version>_amd64.deb` 并安装：
  ```sh
  sudo apt install ./dafeiyu-desktop-rust_<version>_amd64.deb
  dafeiyu --settings
  ```
  安装后程序位于 `/usr/lib/dafeiyu-desktop/dafeiyu`（自动创建 `/usr/bin/dafeiyu` 软链与桌面应用菜单项），依赖系统 `libwebkit2gtk-4.1-0`、`libayatana-appindicator3-1` 与 `libgtk-3-0`。

> **兼容说明**：仓库同样保留了基于 Electron 的历史桌面版打包入口（`npm run package:win` / `npm run package:deb`）及便携安装脚本（`install.ps1` / `install.sh`）。

---

## 使用指南

### 桌宠交互与陪伴
- **基础交互**：左键拖拽移动、甩出触发物理回弹、轻点触发随机反馈；右键菜单可按分类点播全部 106 个动作。
- **休息模式**：右键或设置页点击「让桌宠休息」进入小憩动画，暂停随机动作、漫游与自动碎碎念；轻点桌宠或点击「唤醒桌宠」恢复（休息不影响快捷问答）。
- **碎碎念与气泡**：默认开启 AI 自动碎碎念（每 300 秒一次，可自定义间隔、关闭或开关「碎碎念随机配表情包」），也可手动触发「现在说一句」、发送自定义气泡台词，或展开设置页「表情包图库（27 张）」一键发送配图气泡；点击说话气泡可柔和收起，调用失败直接提示真实原因。
- **系统托盘与自启**：桌宠与设置窗不占用任务栏/Dock，统一通过系统托盘管理（支持打开设置、快捷问答、桌宠聊天、现在碎碎念一句、让桌宠休息/唤醒、回到初始位置、显示/隐藏联动）；设置页支持「登录系统后自动启动」（Windows 写入当前用户启动文件夹 `.lnk`，Linux 写入 `~/.config/autostart/dafeiyu.desktop`）。

### 快捷问答与聊天历史
- **随时唤起**：按全局快捷键 **Ctrl+Alt+空格**（macOS 为 `Command+Alt+空格`）或通过右键/托盘打开，始终在当前鼠标所在屏幕居中显示；支持拖动标题栏、四边/四角缩放（最大高度不超过半屏）、图钉置顶常驻，未固定时点击外部自动隐藏，`Esc` 或关闭按钮结束当前对话。
- **五种模式与多轮追问**：左下角可切换 **问答 / 翻译 / 总结 / 解释 / 桌宠聊天**；`Enter` 发送、`Shift+Enter` 换行（中文输入法确认候选词不误发）。追问自动携带最近 6 轮已完成上下文，支持随时「停止生成」，生成期间可提前输入下一问草稿。
- **富文本排版与复制**：全离线支持 Markdown 标题、表格、嵌套列表、代码块语法高亮及 KaTeX 公式（`$...$`、`$$...$$`、`\(...\)`、`\[...\]`），不访问任何外部 CDN；代码块与回答均支持一键复制。
- **聊天历史记录**：
  - 点击快捷问答标题栏的 **时钟（聊天历史）图标**（或按 `Ctrl+H`）打开历史面板，查看最近保存的对话列表（标题、模式、轮数、时间、模型），支持关键词搜索与按模式（全部 / 问答 / 翻译 / 总结 / 解释 / 桌宠）筛选。
  - 点击任意历史记录即可加载回窗口继续追问；支持整段对话一键 Markdown 复制、重新生成上一条回答、在面板内新建对话、删除单条记录或二次确认清空全部历史。
  - 在设置页 **快捷键与聊天历史** 可自定义保留条数（默认 `20`，范围 `0`–`100`；设为 `0` 关闭记录，下调上限时立即按新上限裁剪），也可导出 / 导入脱敏 JSON 配置备份（不包含任何 API 密钥）。

### 多 AI 供应商与模型切换
- 在设置页「AI 供应商」可添加、编辑、切换和删除多个 OpenAI 兼容接口（支持 DeepSeek、OpenAI、OpenRouter、硅基流动、Ollama 本地等），点击「获取模型」可预览 `/models` 目录，也可手动输入模型 ID 并一键测试连接。
- 快捷问答标题栏可直接切换供应商与模型，修改后与设置页实时同步，且不清空当前对话。
- 软件本体可完全离线播放全部动画；AI 能力使用用户自行配置的兼容接口，费用由所选服务商计费。

---

## 数据目录

用户配置、记忆与历史数据保存在当前用户的数据目录中（设置环境变量 `DAFEIYU_DATA_DIR` 可覆盖路径）：

- **Windows**：`%APPDATA%\dafeiyu\`
- **Linux / macOS**：`${XDG_DATA_HOME:-~/.local/share}/dafeiyu/`

| 文件 | 用途 |
| :--- | :--- |
| `ai-settings.json` | 多 AI 供应商配置与密钥（Unix 权限 `0600`） |
| `preferences.json` | 登录自启、快捷问答全局快捷键、聊天历史保留次数 |
| `assistant-history.json` | 快捷问答历史对话记录（按设置的最近 N 次保留） |
| `dsh-pet/main-config.jsonc` | 桌宠名称、尺寸、占屏比例、动作权重、物理参数与碎碎念间隔 |
| `dsh-pet/memory.json` | 「和大肥鱼聊天（有记忆）」模式对话记忆 |

---

## 开发、测试与打包

### 环境要求
- **Node.js** >= 22.12（构建前端离线 Markdown/KaTeX 资源与运行测试/打包脚本）
- **Rust** >= 1.95（编译 Rust 原生混合版 `crates/`；Linux 还需安装 `pkg-config`、`libgtk-3-dev`、`libwebkit2gtk-4.1-dev`、`libayatana-appindicator3-dev`、`libdbus-1-dev`、`libx11-dev`、`libxext-dev`、`libxdo-dev`）

### 本地开发与测试

```sh
# 1. 安装依赖并构建内嵌前端资源（Rust 后端通过 rust-embed 打包 lib/）
npm ci
npm run build

# 2. 运行 Node 单元测试与本地 HTTP/SSE 接口集成测试
npm test
npm run test:api

# 3. 编译并测试 Rust 原生混合架构
cargo test --workspace
cargo build --release --bin dafeiyu

# 4. 使用 Rust 二进制运行全量接口集成测试与环境自检
./target/release/dafeiyu --check
DAFEIYU_RUST_BIN="$PWD/target/release/dafeiyu" node desktop/api-integration-runner.mjs
```

Windows PowerShell 下验证 Rust 产物（若未安装 MSVC Build Tools，可临时将 WinLibs GCC `mingw64\bin` 置于 `PATH` 首位并使用 `stable-x86_64-pc-windows-gnu` 编译）：

```powershell
$winlibs = "$env:LOCALAPPDATA\Microsoft\WinGet\Packages\BrechtSanders.WinLibs.POSIX.UCRT_Microsoft.Winget.Source_8wekyb3d8bbwe\mingw64\bin"
$env:PATH = "$winlibs;$env:PATH"
cargo +stable-x86_64-pc-windows-gnu test --release --workspace
cargo +stable-x86_64-pc-windows-gnu build --release --bin dafeiyu
.\target\release\dafeiyu.exe --check
.\target\release\dafeiyu.exe --poc-smoke
$env:DAFEIYU_RUST_BIN = "$PWD\target\release\dafeiyu.exe"
node desktop/api-integration-runner.mjs
```

### 跨平台发行打包

**Rust 原生混合版（推荐）**：

```sh
# Windows amd64 便携目录 + ZIP（需先完成 cargo build --release --bin dafeiyu）
npm run package:rust:win   # dist/dafeiyu-desktop-rust_<ver>_win-x64-portable.zip

# Linux amd64 Debian .deb（需先在 Linux 完成 cargo build --release --bin dafeiyu）
npm run package:rust:deb   # dist/dafeiyu-desktop-rust_<ver>_amd64.deb
```

**Electron 兼容版**：

```sh
npm run setup        # 下载随包 Electron 运行时并构建入口
npm run package:win  # dist/dafeiyu-<ver>-win-x64/ + portable.zip
npm run package:deb  # dist/dafeiyu-desktop_<ver>_amd64.deb
npm run package:all  # 同时构建 Windows 与 Debian 产物
```

### GitHub Actions 自动化工作流
- **[.github/workflows/test.yml](.github/workflows/test.yml)**：每次 `push` / `pull_request` 自动在 `ubuntu-latest` 与 `windows-latest` 运行 Node 单元测试、Rust 工作区测试、Release 编译及双端接口集成测试。
- **[.github/workflows/release.yml](.github/workflows/release.yml)**：推送 `v*` 标签（或在 Actions 页面手动触发 `workflow_dispatch`）时，自动在 `windows-latest` 与 `ubuntu-latest` 分别编译验证并打包 **Windows amd64 便携 ZIP** 与 **Linux amd64 `.deb`**，自动生成 `SHA256SUMS.txt` 并发布 GitHub Release。

---

## 来源与许可

- 原项目：[PC2005-cloud/dsh-pet](https://github.com/PC2005-cloud/dsh-pet)，上游同步记录见 [docs/upstream-features-2026-11-11.md](docs/upstream-features-2026-11-11.md)。
- 本项目新增代码采用 **MIT** 协议；原动画、角色、提示词等素材**禁止商用**。二次分发或展示时请保留原项目署名与地址。

---

## 版本记录

### 2.0.0-alpha.3（托盘与表情包联动、历史检索与脱敏备份）
- 升级系统托盘菜单：新增「现在碎碎念一句」「让桌宠休息 / 唤醒桌宠」「回到初始位置」，并实时同步休眠禁用状态与显示/隐藏菜单项；修复最小化设置窗无法从托盘或菜单恢复的问题。
- 补齐广播配图与静态图片路由 parity：Rust 服务端支持 `/dsh-pet-7340/pic/memes/<file>` 及 `POST /dsh-pet-7340/broadcast` 可选 `image` 参数校验（严格池校验与防路径穿越），补齐 `post_pet_chat` 长度与空模型前置校验并移除重复配置读取。
- 设置页新增「碎碎念随机配表情包」开关、27 张表情包图库预览抽屉（懒加载，点击直接发气泡）、内联未保存变更确认栏（替代阻塞式 `confirm()`）、克隆供应商（不复制密钥）以及脱敏配置备份导出 / 导入。
- 快捷问答历史面板新增关键词搜索与模式筛选胶囊（全部 / 问答 / 翻译 / 总结 / 解释 / 桌宠），并支持分层 `Esc` 先清空检索再关闭面板。

### 2.0.0-alpha.2（HIG / Material 3 UI 重构与跨端 bug 修复）
- 基于 Apple HIG Layout 与 Material Design 3 Canonical Layouts 重构设置页（Harbor Porcelain / Deep Abyss Slate、4 断点自适应、滚动高亮导航、动作库分类/收藏/最近使用筛选、自定义气泡、双步退出确认与脱敏诊断复制）与快捷问答浮窗（平面无嵌套弹层、首页快捷模式胶囊、紧凑输入框、Markdown 整段复制、重试生成）。
- 修复 Rust 流式中文 UTF-8 分包解码、CRLF/EOF SSE 解析、双层 `memory.json` 兼容读写、本地回环地址自动绕过系统代理、快捷键 Shift 校验、桌宠聊天模式 parity、同行 `$$...$$` 公式渲染及 Linux GTK/X11 原生画布边界修复。

### 2.0.0-alpha.1（Rust 原生混合架构与快捷问答升级）
- 新增 Rust 原生混合单进程桌面客户端（`crates/`），内置纯 Rust VP9+Alpha 解码、字体渲染、Win32/X11 原生透明窗口、原生级联右键菜单、系统托盘、动态全局快捷键及 axum 本地 HTTP/SSE 服务。
- 重构 Windows 快捷问答唤起机制：引入 `DWMWA_CLOAK` 隐身斗篷、`DWMWA_TRANSITIONS_FORCEDISABLED`、禁用 WebView2 遮挡节流及双帧 `rAF` 同步揭开，彻底解决开窗白屏/错位/旧帧闪烁问题。
- 新增快捷问答聊天历史记录功能：自动持久化最近 N 次对话，支持历史面板查看、恢复续聊、单条删除与清空，并在设置页自定义保留次数（0–100）。
- 升级多 AI 供应商管理与界面：支持多供应商卡片增删改切、常用服务商快捷填充与快捷问答面板内跨供应商切换模型；新增 Windows/Linux amd64 Rust 发行打包脚本与 GitHub Actions 自动构建发布工作流。

### 1.3.2（跨平台功能同步与 Linux 适配完善）
- 全面同步 Windows 与 Linux 双端能力：SSE 流式问答、离线 Markdown/KaTeX 渲染与复制、上游桌宠交互（休息模式、动作频率、占屏上限、拖拽弹簧）及设置页按键录制快捷键。
- 完善 Linux `.deb` 打包、Ayatana 托盘与 `koffi` X11 模块，补齐 Linux Xvfb 图形回归测试。

### 1.3.1 及早期版本
- **1.3.1**：全部 106 段动作加入自动随机池，新增登录系统后自动启动。
- **1.2.0 – 1.2.1**：系统托盘常驻、合并任务栏身份，新增单屏/跨屏甩抛范围配置。
- **1.1.0 – 1.1.1**：支持自建 OpenAI 兼容 AI 接口、设置页暗色模式与自定义图标。
- **1.0.1 – 1.0.3**：修复 Linux/X11 点击穿透与拖动、设置菜单聚焦及暗色主题持久化。
