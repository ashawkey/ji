# np

在已经登录的终端里执行 `np 文件名`。只打开一个 UTF-8 文件，不需要在本地再登录一次，也不需要在服务器上安装图形剪贴板工具。

```sh
cargo build --release --locked
./target/release/np README.md
```

要在别的工作目录运行，把 `target/release/np` 放到远端 shell 的 `PATH`，或从此目录执行 `cargo install --path . --locked`（通常安装到 `~/.cargo/bin`）。

## 在 Ene Web Terminal 里

![Ene 终端内拖选多行并右击](docs/ene-terminal.png)

需要使用包含 `ene/web/src/components/np.ts` 适配的 Ene 前端。若 Hub 使用的是另一份安装，需让它使用更新后的 `ene/web/dist/`。在浏览器刷新页面，再在终端里启动 `np`。不要在带有未保存工作的会话上直接重启 Hub。

鼠标或触控板拖选；双击选词，三击选行；拖到上、下边缘自动滚动。松开后可以右击 **Copy / Paste / Select All**，也可以使用以下快捷键：

| 操作 | macOS | Windows / Linux |
| --- | --- | --- |
| 复制 | ⌘C | Ctrl+Shift+C |
| 粘贴 | ⌘V | Ctrl+Shift+V |
| 全选 | ⌘A | Ctrl+A |
| 保存 | ⌘S | Ctrl+S |
| 查找 | ⌘F | Ctrl+F |
| 撤销 / 重做 | ⌘Z / ⌘Shift+Z | Ctrl+Z / Ctrl+Y |
| 退出 | Ctrl+C | Ctrl+C |

- **复制**：等选区高亮后复制。浏览器提示是否成功；每次最多 1 MiB，选区不会自动覆盖剪贴板。选中内容会经过终端输出，进入共享会话和可能的回放，详见 [设计说明](DESIGN.md)。
- **粘贴**：粘贴替换当前选区，多行粘贴可一次撤销。右键 Paste 依赖浏览器剪贴板读取授权；普通 HTTP 或权限被拒绝时，用键盘粘贴。个别浏览器会保留某些快捷键，例如开发者工具的 Ctrl+Shift+C，可改用菜单。
- **查找**：输入后高亮首个匹配，Enter 查找下一个，Esc 退出查找，保留匹配选区。
- **退出**：有未保存的改动时，按 Ctrl+S 保存或再次按 Ctrl+C 放弃。Esc 取消退出。

## 其他终端

基础编辑、鼠标、Ctrl+S/F/A/Z/Y/C 不依赖 Ene。没有适配时，终端通常不会把 ⌘C、右键菜单等事件交给编辑器。可以按 **F2** 暂停鼠标捕获，重新拖选可见文字并使用终端的复制操作，再按 F2 恢复。或选中文字后按 **F6**，手动请求支持 OSC 52 的终端复制原文；此操作没有成功回执。

tmux、screen 等中间层可能过滤私有 OSC 协议。首次试用请直接在 Ene 终端执行 `np`，不经过复用器。适合配置、脚本、笔记等普通文件，不面向超大日志或二进制文件。

## 测试

```sh
cargo test --locked
cargo build --locked && python3 tests/pty.py  # Linux：真实 PTY 鼠标、协议、保存和终端恢复
```
