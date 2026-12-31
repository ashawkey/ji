# ji · 字

[English README](../README.md)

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

脚本会按平台下载预编译程序，对照发布页的 `SHA256SUMS` 校验后再安装。重复执行即可升级。可通过环境变量 `JI_INSTALL_DIR` 自定义目录、`JI_VERSION` 指定版本（如 `v0.3.1`）。

也可以在 [GitHub Releases](https://github.com/ashawkey/ji/releases/latest) 手动下载 `ji-系统-架构`（Windows 带 `.exe`），重命名为 `ji` 或 `ji.exe` 放入 `PATH`。Linux 和 macOS 请执行 `chmod +x ji`。`aarch64` 对应 ARM64，包括 Apple Silicon。

## 打开与阅读

用法：`ji [-R] [+行号] FILE[:行[:列]]`

```sh
ji +42 README.md      # 跳到第 42 行
ji src/main.rs:12:5   # 第 12 行、第 5 列
ji .                  # 浏览当前目录，选择文件
ji -R app.log         # 锁定只读
git diff | ji         # Unix：阅读管道输入
```

文件不存在时，ji 打开空白缓冲区。首次按 **Ctrl+S** 会创建文件和缺少的父目录，即使没有输入内容也能保存空文件。

只读时用 `h` / `j` / `k` / `l` 向左、下、上、右移动，`g` / `G` 跳到文首 / 文末，`q` 退出。按 `/` 查找，Esc 关闭查找后用 `n` / `N` 跳到下一个 / 上一个匹配。

`readonly` 切换只读。Unix 下 `cmd | ji` 默认进入阅读模式，按 `i` 可编辑，再用 `saveas patch.txt` 另存。`-R` 锁定只读，不能用 `i` 或 `readonly` 解锁。

## 命令栏

按 **Ctrl+P** 打开命令栏，冒号 `:` 已自动填好，直接输入命令即可。按 **Esc** 或再按 **Ctrl+P** 关闭。

例如，按 **Ctrl+P**，输入 `theme light` 并回车即可切换到浅色主题。也可以输入 `th` 后按 **Tab**，用 ↑/↓ 预览主题，Enter 应用，Esc 取消。

最多显示 6 个候选。用 ↑/↓ 选择，Tab 补全，Enter 执行选中的命令。未主动选择时，Enter 只执行完整命令名、别名或唯一前缀（如 `n` 切换行号、`c` 复制）。关键词如 `color`、`clip` 只用于筛选。命令栏粘贴只取第一行，不会自动执行。

`help` 查看快捷键。用 `history` 或在命令栏按 **Ctrl+R** 搜索本次会话的命令，Enter 只填入命令，再按一次才执行。

| 命令示例 | 用途 |
| --- | --- |
| `42`、`12:5`、`+5`、`-3`、`50%` | 跳到指定行、行列、相对行或百分比位置，也可写 `goto 42` |
| `@main`、`symbols`、`info` | 按名称筛选符号、列出符号、查看文件信息 |
| `open`、`open src/main.rs:12`、`recent` | 浏览目录、打开文件并定位、查看本次会话的最近文件 |
| `comment`、`duplicate`、`moveup`、`movedown` | 切换行注释、重复行、上移或下移行 |
| `changes`、`nextchange`、`prevchange` | 查看相对上次保存的改动，跳到下一处或上一处 |
| `diff`、`diff disk`、`diff git` | 检测到外部改动时默认与磁盘比较，否则与 Git `HEAD` 比较；也可显式指定 |

文件列表中可输入名称筛选，用 ↑/↓ 选择，Enter 进入目录或打开文件，← 返回上级。`@` 是轻量的声明和 Markdown 标题搜索，不依赖语言服务器。`open` 和 `saveas` 的路径可用 Tab 补全。有未保存的改动时不能切换文件。`saveas copy.txt` 不覆盖已有文件；`reload` 从磁盘重载，有未保存的改动时须按 `y` 确认放弃。

### 查找与替换

- `find`（Ctrl+F）或 `replace` 会带入单行选区。查找默认不区分大小写，Ctrl+T 切换大小写敏感，Ctrl+W 切换整词，Ctrl+R 切换正则。Enter / ↓ 找下一个，Shift+Enter / ↑ 找上一个，Esc 退出并保留选区。
- `replace` 中用 Tab 切换查找框和替换框。在替换框按 Enter 替换当前匹配，Ctrl+A 全部替换。正则替换可用 `$1` 引用捕获组。

## 设置与 `~/.ji.yaml`

`config` 打开设置面板，↑/↓ 选项，←/→ 或 Enter 改值，Esc 关闭。修改立即生效，**不会自动写入配置文件**。只有执行 `config save` 或在设置面板按 **Ctrl+S** 才保存。`config reset` 只把当前会话恢复为默认设置，不改磁盘文件。保存会重写整份 YAML，不保留注释和排版；只读模式、无效配置或配置被其他会话修改时会拒绝保存。

启动时读取 `~/.ji.yaml`，`JI_THEME` 优先于文件中的主题。配置用平铺的 YAML，各项直接写在顶层，未写的项使用默认值。例如：

```yaml
theme: nord
numbers: relative
wrap: false
tabsize: 4
indent: auto
remember: true
```

设置名也是命令名：

- `theme nord` 选择主题，可选 `dark`、`light`、`nord`、`dracula`、`gruvbox`、`solarized`、`monochrome`。`numbers relative` 显示相对行号，也可用 `on` / `off`。`language rust` 指定语言，`language auto` 恢复自动识别。
- 默认 `indent auto` 根据文件内容推断缩进（如 2 个空格、4 个空格或 Tab），没有线索时用 4 个空格。打开、重载文件和粘贴多行后会重新识别。可用 `indent 2`、`indent 4` 或 `indent tab` 手动指定（空格数支持 1–8）。
- `tabsize 4` 只设置已有 Tab 字符的显示宽度（1–16 列）；`scroll 3` 设置滚轮步长（1–100 行）。
- `wrap`、`guides`、`whitespace`、`highlight`、`autoindent`、`pairs`、`completion`、`status`、`remember` 用 `on` / `off` 控制，如 `wrap off`；YAML 中用 `true` / `false`。
- `remember` 默认关闭。执行 `remember on` 后，切换文件或退出时将位置单独记入 `~/.ji-positions.yaml`，最多 100 条。显式指定的行列优先。

## 编辑视图

![深色主题下的 Python 高亮、当前行和缩进参考线](editor-dark.png)

- `numbers` 切换行号。点击行号选择整行，沿行号拖动选择多行。软折行不重复编号；窗口窄于 26 列时自动隐藏行号。
- `theme` 切换深浅色，选区和光标位置不变。默认深色，启动浅色用 `JI_THEME=light ji example.py`，也可在 shell 中设置 `export JI_THEME=light`。
- 根据文件名或扩展名识别 Python、Rust、JavaScript、TypeScript、Shell、JSON、YAML、TOML、Markdown 等。未识别的文件按纯文本打开。内置语法来自 [two-face](https://docs.rs/two-face/)，无需运行时下载，许可见 `ji --licenses`。
- **单词补全**：在词尾输入至少两个字符后按 **Tab**。例如，文件里已有 `user_name` 和 `user_id`，输入 `us` 后连续按 Tab 就能在两者之间切换。直接继续输入即可，按一次 **Ctrl+Z** 可退回 `us`。
- 补全区分大小写，也会检索尚未保存的内容。先从光标处向前找，再向后找，最多保留 32 个不同的候选，跳过超过 256 字节的词。有选区或没有匹配时 Tab 仍用于缩进。执行 `completion off` 可关闭正文补全，不影响命令栏。
- Enter 继承缩进，在 Python 的 `:` 或代码的 `{` 后增加一级。Tab / Shift+Tab 缩进或回退选中行，行首 Backspace 按缩进退格。`pairs on` 开启自动配对和选区包裹；粘贴不自动改写缩进。
- 选中完整单词时，视口内的同词会弱高亮。光标旁的配对括号也会高亮（向相应方向扫描最多 64 KiB，不解析字符串和注释）。
- 点击状态栏的 `^P Commands`、行列号或语言可打开相应命令提示。`help` 中输入文字即可筛选。
- `zen` 切换专注模式。文本超过 4 MiB 时自动停用软折行、语法高亮和正文补全；仅原始快照和当前文本都小于 512 KiB 时实时标记未保存的改动。
- 状态栏显示文件名、未保存标记 `●`、选区长度、行列位置；宽屏还会显示编码和语言。建议使用支持真彩色的终端。

### 编辑快捷键

如果终端拦截组合键，按 **Ctrl+P** 后输入对应命令。可在 `help` 中搜索按键或命令名。

| 快捷键 | 操作 | 命令 |
| --- | --- | --- |
| Ctrl+← / → | 按词移动 | `wordleft` / `wordright` |
| Ctrl+Shift+← / → | 按词选择 | `selectwordleft` / `selectwordright` |
| Ctrl+Backspace / Delete | 向左 / 右删除一个词，有选区时删除选区 | `deletewordleft` / `deletewordright` |
| Ctrl+/ | 切换当前行或选中行的注释 | `comment` |
| Ctrl+Shift+K | 删除当前行或选中行 | `deleteline` |
| Alt+↑ / ↓ | 上移 / 下移行 | `moveup` / `movedown` |
| Alt+Shift+↑ / ↓ | 向上 / 向下复制行 | `duplicateup` / `duplicate` |
| `Ctrl+Shift+\` | 跳到光标旁括号的另一端 | `bracket` |
| Alt+← / → | 在当前文件的跳转历史中后退 / 前进 | `back` / `forward` |
| Ctrl+D | 选中当前词，再按加入下一处匹配 | `selectnext` |

跳转历史记录行号、符号、查找、括号和改动位置等跳转，不记录每次方向键移动。打开或重载文件会清空历史。

传统终端可能把 Ctrl+Shift+K 和 Ctrl+K 都发成复制键，这时请用 `deleteline`，ji 不会猜测是否要删行。部分 Unix 终端中 Ctrl+7、Ctrl+4 分别与注释、括号跳转共用编码。若 Ctrl+Backspace 被发成普通退格或 Ctrl+H，ji 只按普通退格处理，向左删词可用 `deletewordleft`。

### Ctrl+D 多处编辑

把光标放在 `name` 上，按两次 **Ctrl+D** 就能同时选中两处 `name`，不会选到 `username`。继续按可逐个加入更多匹配，查到文件末尾会从头继续。若先手动选中一段文本，则按选中文字匹配，不要求整词。两种方式都区分大小写。

- 状态栏显示光标数。输入、粘贴和删除同时作用于所有位置；每次按键或整次粘贴可一次撤销。复制时按文件顺序用换行分隔各选区。
- **Esc** 回到最后一个光标；移动光标、点击正文或进入查找也会结束多处编辑。移动行、注释等行操作请先按 Esc。
- 多光标时 Tab 插入一级缩进，Enter 插入换行，不触发单词补全、自动缩进或自动配对。

## 选择与剪贴板

![终端内置右键菜单](terminal-menu.png)

鼠标或触控板拖选；双击选词，三击选行；拖到上、下边缘自动滚动。

在支持 `app-menu` 的终端中，右键默认打开 ji 菜单。sshy 中按住 **Shift** 再点右键可临时打开 sshy 菜单。只有终端本身能屏蔽系统菜单；若出现两个菜单，可用 `JI_RIGHT_CLICK_MENU=0 ji 文件名` 关闭内置右键，或用 `JI_RIGHT_CLICK_MENU=1` 强制开启。也可以执行 `menu`，用方向键选择，Enter 确认，Esc 关闭。

- **复制原文**：选中后按 **Ctrl+K**、执行 `copy` 或使用内置菜单的 **Copy**，通过 OSC 52 请求终端写入本机剪贴板，最多 1 MiB。终端可能禁用或限制写入，发送不代表复制成功。
- **屏幕复制**：如果 OSC 52 不可用，执行 `screen`（或选 **Screen Copy**）暂停鼠标捕获并隐藏行号与缩进线。重新拖选可见文本后使用终端的复制功能，按 Esc 或再次执行 `screen` 恢复。屏幕选择可能改变 Tab 和折行。
- **粘贴**：本地可直接点击 **Paste**、按 `Ctrl+V` 或执行 `paste`。Windows 使用系统剪贴板，macOS 使用 `pbpaste`，Linux 需要 `wl-paste`（Wayland）或 `xclip` / `xsel`（X11）。SSH 会话或无法读取剪贴板时，请用终端的 `⌘V` 或 `Ctrl+Shift+V`。直接粘贴和终端的 bracketed paste 都会保留原缩进，并可一次撤销。

| 操作 | 命令 | 通用快捷键 | 终端转发组合键时也可用 |
| --- | --- | --- | --- |
| 复制 | `copy` | Ctrl+K | ⌘C / Ctrl+Shift+C |
| 全选 | `selectall` | Ctrl+A | ⌘A |
| 保存 | `save` / `w` | Ctrl+S | ⌘S |
| 查找 | `find` | Ctrl+F | ⌘F |
| 撤销 / 重做 | `undo` / `redo` | Ctrl+Z / Ctrl+Y | ⌘Z / ⌘Shift+Z / Ctrl+Shift+Z |
| 退出 | `quit` / `q` | Ctrl+C | |

传统终端可能把 `Ctrl+Shift+C` 发成 `Ctrl+C`，或直接拦截快捷键。无法区分时请用 **Ctrl+K** 或 `copy`。有未保存的改动时，再按一次 Ctrl+C 才会放弃；Ctrl+S 保存，Esc 取消退出。

### 可选：支持应用选区的终端

![终端提供的复制粘贴菜单](terminal-selection.png)

在支持 [应用选区扩展](../DESIGN.md#可选的应用选区扩展) 的 sshy 或 Ene 中，连接 Linux 或 macOS 主机后直接运行 `ji 文件名`，不需要 SSH 转发环境变量。如果 ji 运行在 Windows 主机上，请用 `Ctrl+K` 复制。按 `⌘C` 或 `Ctrl+Shift+C` 时，终端把复制请求排在鼠标操作之后，ji 从文档中取出最新选区，通过 OSC 52 发回原文。跨屏内容、Tab 和换行都不依赖屏幕显示。上图是交还终端处理右键时的示例。

- 未设置 `TERM_SELECTION`：只声明快捷键和菜单能力，拖选不会额外发送选区原文。
- `TERM_SELECTION=1`：还会自动发送选区快照，供依赖快照的终端使用。快照和主动复制的内容都可能被共享会话或终端回放记录。
- `TERM_SELECTION=0`（或其他非 `1` 的值）：关闭 OSC 777 扩展，仍可用 **Ctrl+K** 主动复制。遇到终端误解私有消息时可用此选项。tmux、screen 等也可能过滤控制序列。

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
