# Agent Hub

轻量级跨平台（macOS & Linux）本地 AI Coding Agent 统筹台，基于 **Tauri v2 + Rust + React + TypeScript + Tailwind CSS** 构建，提供**系统托盘气泡（Tray Popover）**与**完整桌面看板（Main Dashboard）**双窗口体验。

## 核心功能

- **Codex（Coding Plan 额度 + 工作会话）**
  - 自动读取 `~/.codex/sessions/` 中最新的 `.jsonl` / `.jsonl.zst` 会话日志，展示 Coding Plan 套餐名称、5h / Weekly 等滚动窗口占用百分比与重置倒计时。
  - 只读查询 `~/.codex/state_5.sqlite` 并结合本地进程检测，追踪活跃与历史会话（标题、项目目录、模型、Git 分支、Token 用量）。
- **Antigravity（本地工作会话 + 活跃统计）**
  - 只读查询 `~/.gemini/antigravity/conversation_summaries.db`，实时呈现运行中与空闲会话、工作区目录、步数及今日/7 日活跃统计（当前以本地实时活跃模式展示）。
- **DeepSeek API（官方余额监控）**
  - 调用官方 `GET https://api.deepseek.com/user/balance`，展示可用状态、总余额及充值/赠送明细（优先展示 CNY）。
- **托盘气泡 + 主看板 + 快捷操作**
  - 菜单栏 / 系统托盘实时显示运行中会话数（macOS 标题栏显示 `⚡N`），左键弹出 `380×520` 紧凑气泡，右键提供打开主看板、立即刷新、退出菜单；关闭主窗口默认最小化到托盘。
  - 一键打开项目目录、在项目目录打开终端（macOS 优先 iTerm / Terminal，Linux 自动探测 `$TERMINAL` 与主流终端）、拉起对应 Agent 应用/网页，以及安全终止独立的 `codex` CLI 会话进程（内置双重确认与严格进程白名单校验，防止误杀宿主应用或系统进程）。

---

## 快速启动

### 1. 直接运行已构建的 macOS 应用

```bash
open "src-tauri/target/release/bundle/macos/Agent Hub.app"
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

1. **应用内设置（推荐）**：打开主看板 → **设置 Settings**，输入 DeepSeek API Key 并保存。
   - 配置文件持久化至 `<config_dir>/agent-hub/config.json`（macOS 为 `~/Library/Application Support/agent-hub/config.json`，Linux 为 `~/.config/agent-hub/config.json`）。
   - Unix 系统下自动设置目录权限 `0700`、文件权限 `0600`；前端仅展示脱敏预览（如 `sk-****1234`），不会回传或打印明文 Key。
2. **环境变量**：启动前导出 `DEEPSEEK_API_KEY`：
   ```bash
   export DEEPSEEK_API_KEY="sk-your-key"
   ```

应用内设置同时支持自定义刷新间隔（`5s–3600s`，默认 `15s`）以及 `codexHome` / `antigravityHome` 路径（支持 `~/` 展开）。

---

## 扩展新的 Agent Provider

后端数据采集模块位于 `src-tauri/src/providers/`，新增一个 Agent Provider 只需 3 步：

1. **新增采集模块**：在 `src-tauri/src/providers/` 下创建 `<agent>.rs`，实现采集函数，返回 `AgentQuotaSummary`（支持 `CodingPlan`、`ApiBalance`、`ActivityOnly` 三种视图模型）及可选的 `Vec<WorkingSession>`。
2. **接入并发聚合**：在 `src-tauri/src/providers/mod.rs` 的 `collect_snapshot` 中使用 `tokio::join!`（本地 SQLite/文件/进程扫描请用 `tokio::task::spawn_blocking`）并发采集并合并结果；如需新的路径或凭证，在 `ProviderConfig` 与 `src-tauri/src/config.rs` 中补充字段。
3. **注册快捷启动（可选）**：在 `src-tauri/src/actions.rs` 的 `open_agent_app` 中为新的 `agent_id` 添加对应的桌面应用或网页入口。

---

## 测试与校验

```bash
# 前端类型检查与构建
npm run typecheck && npm run build

# Rust 单元测试
export SDKROOT="/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk" # macOS
cargo test --manifest-path src-tauri/Cargo.toml --all-targets
```
