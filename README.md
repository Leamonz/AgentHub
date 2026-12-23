# Agent Hub

轻量级跨平台（**macOS、Windows、Linux** — 桌面端 + 无 GUI 独立 CLI）本地 AI Coding Agent 统筹台。桌面端基于 **Tauri v2 + Rust + React + TypeScript + Tailwind CSS** 构建，提供**系统托盘气泡（Tray Popover）**与**完整桌面看板（Main Dashboard）**双窗口体验；终端 / 服务器等无 GUI 环境可直接运行零依赖的独立 `agent-hub-cli`。

## 架构概览（Cargo Workspace）

```text
.
├── crates/
│   ├── agent-hub-core/   # 核心数据模型、配置管理、Provider 采集器与进程操作（零 GUI 依赖）
│   └── agent-hub-cli/    # 独立终端 CLI（零 WebKit/GTK/Tauri 依赖）
├── src-tauri/            # Tauri v2 桌面壳、系统托盘（含 Wayland/AppIndicator 定位回退）与 IPC 命令
└── src/                  # React + TypeScript + Tailwind CSS 前端界面
```

## 核心功能

- **Codex（Coding Plan 额度 + 工作会话）**
  - 自动查询官方实时额度并回退读取 `~/.codex/sessions/` 中最新的 `.jsonl` / `.jsonl.zst` 会话日志，展示 Coding Plan 套餐名称、5h / Weekly 等滚动窗口占用百分比与重置倒计时。
  - 只读查询 `~/.codex/state_5.sqlite` 并结合本地进程检测，追踪活跃与历史会话（标题、项目目录、模型、Git 分支、Token 用量）。
- **Antigravity（实时额度 + 本地工作会话）**
  - 自动查询 `agy usage --json` 并只读查询 `~/.gemini/antigravity/conversation_summaries.db`，实时呈现运行中与空闲会话、工作区目录、步数及今日/7 日活跃统计。
- **DeepSeek API（官方余额监控）**
  - 调用官方 `GET https://api.deepseek.com/user/balance`，展示可用状态、总余额及充值/赠送明细（优先展示 CNY）。
- **托盘气泡 + 主看板 + 快捷操作**
  - 菜单栏 / 系统托盘实时显示运行中会话数（macOS 标题栏显示 `⚡N`），左键弹出 `380×520` 紧凑气泡，右键提供打开主看板、立即刷新、退出菜单；关闭主窗口默认最小化到托盘。
  - 一键打开项目目录、在项目目录打开终端（macOS 优先 iTerm / Terminal，Windows 使用 Windows Terminal / PowerShell / cmd，Linux 自动探测 `$TERMINAL` 与主流终端）、拉起对应 Agent 应用/网页，以及安全终止独立的 `codex` CLI 会话进程（内置双重确认与严格进程白名单校验，防止误杀宿主应用或系统进程）。

---

## 独立 CLI（无 GUI 环境 / 终端使用）

`agent-hub-cli` 仅依赖 `agent-hub-core`，不包含任何 Tauri / WebKit / GTK / AppIndicator 依赖，可在 SSH 服务器、WSL 或无桌面 Linux 环境中直接编译运行。

### 构建

```bash
cargo build -p agent-hub-cli --release
# 产物位于 target/release/agent-hub-cli（Windows 为 target\release\agent-hub-cli.exe）
```

### 常用命令

```bash
# 默认总览（额度 + 最近会话）
./target/release/agent-hub-cli

# 查看各 Provider 额度 / 余额 / 活跃度
./target/release/agent-hub-cli status

# 列出会话（支持按运行状态、Agent 与数量筛选）
./target/release/agent-hub-cli sessions --running --agent codex --limit 10
./target/release/agent-hub-cli sessions --agent antigravity

# 安全终止运行中的 Codex CLI 进程（非交互环境需加 --yes）
./target/release/agent-hub-cli stop <PID>
./target/release/agent-hub-cli stop <PID> --yes

# 查看或修改持久化配置（DeepSeek Key 在输出中始终脱敏）
./target/release/agent-hub-cli config show
./target/release/agent-hub-cli config set --refresh-interval 30 --codex-home ~/.codex
./target/release/agent-hub-cli config set --deepseek-api-key "sk-your-key"
```

全局参数：
- `--watch [SECS]`：持续刷新输出（省略秒数时使用配置中的刷新间隔）。
- `--json`：输出机器可读 JSON（配合 `--watch` 时输出单行 NDJSON，无清屏与 ANSI 转义）。
- `--no-color`：禁用终端彩色输出。
- `--force` / `-f`：跳过本地磁盘 TTL 缓存（默认实时额度缓存 `120s` / `60s`），强制重新采集。

---

## 桌面端快速启动与打包

### 1. 直接运行已构建的 macOS 应用

```bash
open "target/release/bundle/macos/Agent Hub.app"
```

### 2. 开发模式（热重载）

```bash
./scripts/dev.sh
```

> 脚本会自动将 `$HOME/.cargo/bin` 与 `$HOME/.local/bin` 加入 `PATH`，并在 macOS 上按需设置 `SDKROOT="/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk"`（避免 CommandLineTools 中新版 SDK 与本地 clang/TAPI 链接器版本不匹配）。

### 3. 本地打包构建

**macOS：**

```bash
# 仅构建 .app（推荐，最快）
./scripts/build.sh --bundles app

# 构建默认全部产物（.app + .dmg）
./scripts/build.sh
```

**Windows：**

请先安装以下前置依赖：
- **Visual Studio C++ Build Tools**（勾选 "Desktop development with C++" / MSVC v143 + Windows SDK）
- **Microsoft Edge WebView2 Runtime**（Windows 11 默认内置，Windows 10 按需安装）
- **Node.js 20+** 与 **Rust stable（MSVC toolchain）**

```powershell
npm install
npm run tauri -- build
```

**Linux（Ubuntu / Debian 示例）：**

请先安装 Tauri v2 与系统托盘所需的 WebKitGTK / AppIndicator 系统依赖：

```bash
sudo apt-get update
sudo apt-get install -y \
  build-essential curl wget file pkg-config \
  libwebkit2gtk-4.1-dev \
  libssl-dev \
  libayatana-appindicator3-dev \
  librsvg2-dev \
  libxdo-dev

npm install
./scripts/build.sh
```

---

## 配置 DeepSeek API Key

有两种方式（优先级：应用内设置 > 环境变量）：

1. **应用内设置 / CLI 配置（推荐）**：打开主看板 → **设置 Settings**，输入 DeepSeek API Key 并保存，或使用 `agent-hub-cli config set --deepseek-api-key`。
   - 配置文件持久化至 `<config_dir>/agent-hub/config.json`（macOS 为 `~/Library/Application Support/agent-hub/config.json`，Windows 为 `%APPDATA%\agent-hub\config.json`，Linux 为 `~/.config/agent-hub/config.json`）。
   - Unix 系统下自动设置目录权限 `0700`、文件权限 `0600`；前端与 CLI 仅展示脱敏预览（如 `sk-****1234`），不会回传或打印明文 Key。
2. **环境变量**：启动前导出 `DEEPSEEK_API_KEY`：
   ```bash
   export DEEPSEEK_API_KEY="sk-your-key"
   ```

设置同时支持自定义刷新间隔（`5s–3600s`，默认 `15s`）以及 `codexHome` / `antigravityHome` 路径（支持 `~/` 展开）。

---

## 扩展新的 Agent Provider

后端数据采集模块位于 `crates/agent-hub-core/src/providers/`，新增一个 Agent Provider 只需 3 步：

1. **新增采集模块**：在 `crates/agent-hub-core/src/providers/` 下创建 `<agent>.rs`，实现采集函数，返回 `AgentQuotaSummary`（支持 `CodingPlan`、`ApiBalance`、`ActivityOnly` 三种视图模型）及可选的 `Vec<WorkingSession>`。
2. **接入并发聚合**：在 `crates/agent-hub-core/src/providers/mod.rs` 的 `collect_snapshot` 中使用 `tokio::join!`（本地 SQLite/文件/进程扫描请用 `tokio::task::spawn_blocking`）并发采集并合并结果；如需新的路径或凭证，在 `ProviderConfig` 与 `crates/agent-hub-core/src/config.rs` 中补充字段。
3. **注册快捷启动（可选）**：在 `src-tauri/src/actions.rs` 的 `open_agent_app` 中为新的 `agent_id` 添加对应的桌面应用或网页入口。

---

## 测试与校验

```bash
# 前端类型检查与构建
npm run typecheck && npm run build

# Rust 全工作区测试（macOS 需按需设置 SDKROOT）
export SDKROOT="/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk" # macOS
cargo test --workspace

# 无 GUI 环境下仅测试核心库与 CLI
cargo test -p agent-hub-core -p agent-hub-cli

# 仅测试桌面端 crate
cargo test -p agent-hub
```
