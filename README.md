# ji · 字

`ji` 取自日语「文字（もじ）」中「字（じ）」的读音。

在已经登录的终端里执行 `ji 文件名`。只打开一个 UTF-8 文件，不需要在本地再登录一次，也不需要在服务器上安装图形剪贴板工具。

## 安装或升级

无需 Rust 或管理员权限。通过 SSH 编辑文件时，在**远端服务器**的终端执行安装命令。

**Linux / macOS**（x86_64、ARM64；Bash 或 Zsh）

```sh
(set -o pipefail; curl -fsSL https://github.com/ashawkey/ji/releases/latest/download/install.sh | sh)
```

默认安装到 `~/.local/bin/ji`。如果找不到命令，请将 `export PATH="$HOME/.local/bin:$PATH"` 加入 shell 配置并重新打开终端，或直接运行 `~/.local/bin/ji`。

**Windows PowerShell**（x64、ARM64）

```powershell
irm https://raw.githubusercontent.com/ashawkey/ji/main/install.ps1 | iex
```

默认安装到 `%LOCALAPPDATA%\Programs\ji`，并加入用户 `PATH`。推荐在 Windows Terminal 中使用。如果新窗口还找不到 `ji`，请重启终端应用或重新登录。

```sh
ji --version
ji README.md
```

脚本会按平台下载预编译程序，对照发布页的 `SHA256SUMS` 校验后再安装。重复执行即可升级。可通过环境变量 `JI_INSTALL_DIR` 自定义目录、`JI_VERSION` 指定版本（如 `v0.1.0`）。

也可以在 [GitHub Releases](https://github.com/ashawkey/ji/releases/latest) 手动下载 `ji-系统-架构`（Windows 带 `.exe`），重命名为 `ji` 或 `ji.exe` 放入 `PATH`。Linux 和 macOS 请执行 `chmod +x ji`。`aarch64` 对应 ARM64，包括 Apple Silicon。

## 编辑视图

![深色主题下的 Python 高亮、当前行和缩进参考线](docs/editor-dark.png)

- **F3** 切换行号。点击行号选择整行，沿行号拖动选择多行。软折行不重复编号；窗口窄于 26 列时自动隐藏行号。
- **F4** 切换深浅色，选区和光标位置不变。默认深色，启动浅色用 `JI_THEME=light ji example.py`，也可在 shell 中设置 `export JI_THEME=light`。
- 根据文件名或扩展名识别 Python、Rust、JavaScript、TypeScript、Shell、JSON、YAML、TOML、Markdown 等。未识别的文件按纯文本打开。内置语法来自 [two-face](https://docs.rs/two-face/)，无需运行时下载，许可见 `ji --licenses`。
- 状态栏显示文件名、未保存标记 `●`、选区长度、行列位置；宽屏还会显示编码和语言。建议使用支持真彩色的终端。

## 选择与剪贴板

![终端内置右键菜单](docs/terminal-menu.png)

鼠标或触控板拖选；双击选词，三击选行；拖到上、下边缘自动滚动。右键打开菜单。终端拦截右键时，按 **F7** 打开内置菜单，方向键选择，Enter 确认，Esc 关闭。

- **复制原文**：选中后按 **F6** 或使用内置菜单的 **Copy**，通过 OSC 52 请求终端写入本机剪贴板，最多 1 MiB。终端可能禁用或限制写入，发送不代表复制成功。
- **屏幕复制**：如果 OSC 52 不可用，按 **F2**（或 **Screen Copy**）暂停鼠标捕获并隐藏行号与缩进线。重新拖选可见文本后使用终端的复制功能，再按 F2 恢复。屏幕选择可能改变 Tab 和折行。
- **粘贴**：在终端使用 `⌘V` 或 `Ctrl+Shift+V`。内置菜单 **Paste…** 提示使用这些快捷键，不向本机请求剪贴板内容。支持 bracketed paste 的终端可原样插入多行文本并一次撤销。

| 操作 | 通用快捷键 | 终端转发组合键时也可用 |
| --- | --- | --- |
| 复制 | F6 | ⌘C / Ctrl+Shift+C |
| 全选 | Ctrl+A | ⌘A |
| 保存 | Ctrl+S | ⌘S |
| 查找 | Ctrl+F | ⌘F |
| 撤销 / 重做 | Ctrl+Z / Ctrl+Y | ⌘Z / ⌘Shift+Z / Ctrl+Shift+Z |
| 退出 | Ctrl+C | |

传统终端可能把 `Ctrl+Shift+C` 发成 `Ctrl+C`，或直接拦截快捷键。无法区分时请用 **F6**。有未保存的改动时，再按一次 Ctrl+C 才会放弃；Ctrl+S 保存，Esc 取消退出。查找时 Enter 找下一个，Esc 保留匹配选区并退出查找。

### 可选：支持应用选区的终端

![终端提供的复制粘贴菜单](docs/terminal-selection.png)

普通终端不需要任何配置。支持 [应用选区扩展](DESIGN.md) 的终端可声明 `TERM_SELECTION=1`，从而直接复制跨屏原文、反馈写入结果，并在权限允许时提供右键粘贴。此时用 `⌘C` 或 `Ctrl+Shift+C` 复制，**F6 仍然走 OSC 52**。

SSH 通常不会转发这个变量。仅当本机终端已支持该扩展时，才在远端执行 `TERM_SELECTION=1 ji 文件名`。tmux、screen 等可能过滤扩展。选区会进入终端输出和可能的回放；与他人共享终端时，可用 `TERM_SELECTION=0 ji 文件名` 禁用选区同步。

## 从源码构建与测试

仅从源码构建需要 Rust 稳定版：

```sh
cargo build --release --locked
./target/release/ji --version
cargo test --locked
cargo build --locked && python3 tests/pty.py  # Linux：真实 PTY 鼠标、协议、保存和终端恢复
```

## 发布

推送 `main` 或手动运行 [Release 工作流](https://github.com/ashawkey/ji/actions/workflows/release.yml) 仅构建、测试和校验，不发布。发布新版本时，更新 `Cargo.toml` 和 `Cargo.lock`，推送提交并确认工作流通过，再推送对应标签：

```sh
version=$(cargo pkgid | sed 's/.*[#@]//')
git tag "v$version"
git push origin "v$version"
```

只有与包版本匹配的 `vX.Y.Z` 标签才会发布。六个平台的构建和安装检查全部通过后，工作流自动创建 GitHub Release，附带二进制文件、安装脚本和校验清单。macOS ARM64 在 Intel Mac 上交叉编译，验证架构、签名和安装文件，不在该 runner 上执行 ARM 程序。
