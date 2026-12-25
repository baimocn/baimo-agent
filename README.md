# Baimo Agent

[Baimo OS](https://github.com/baimocn/baimo-os) 的可选 Linux 用户会话服务。AI-1 接入 COSMIC Launcher 和 libcosmic 原生 Wayland 浮窗，支持单次流式问答、停止与复制。服务只接收调用者提交的文本，不读取桌面、文件、剪贴板或输入法历史，不执行模型输出。没有内置模型或自动下载。

## W1.1 / W1.2 · Rust 项目工作空间

`baimo-workspace` 是独立命令行客户端。复用同一个 Agent1 的 Destination 和 OpenStream，不改变问答浮窗的权限。模型对每轮返回一个结构化动作，客户端校验参数，在私有草稿中执行。当前支持 Git 项目中的小型 UTF-8 文本任务，测试器固定为 Python 标准库 unittest。图形桌面按需启用，见下文。

依赖 Rust 1.89 或更高、Git、Python、Bubblewrap 和具有 cgroup v2 的 systemd 用户会话。需要已配置的 baimo-agent 用户服务。仓库内执行 `cargo build --locked --bin baimo-workspace` 即可单独构建，无需重装 UI。安装脚本也会安装此命令。

下例假设已经安装客户端，当前目录是 baimo-os 主仓。首次运行前检查要授权的路径和目标模型。明确允许云端接收任务、所列文件内容及测试反馈后，才给 run 添加 `--allow-remote`。回环云网关的服务必须设置 `BAIMO_CLOUD_GATEWAY=1`。

```bash
target=$(baimo-workspace destination)
printf '%s\n' "$target"
id=$(printf '%s\n' '为 baimo-os 的 --help 添加 Python unittest 测试，验证已有子命令，执行后总结。' |
  baimo-workspace create . --read baimo-os --new tests/test_help.py)
baimo-workspace status "$id"
baimo-workspace run "$id" --target "$target" --allow-remote --steps 16
baimo-workspace diff "$id"
baimo-workspace deliver "$id"
```

- `list` 列出任务，`status ID` 查看计划、授权路径、固定提交、动作回执和结果。create 只读取指定仓库 HEAD 的普通文件，忽略未提交修改。--read 只读，--edit 可以替换，--new 仅允许在快照中新增指定路径。路径相对仓库根，可含中文和空格，不接收隐藏路径、链接、子模块或通配符。最多 32 个文件，每个 16 KiB，目标文本 2 KiB。
- `run` 首次执行或从最后的原子检查点恢复。目标绑定后禁止更换。模型可用 plan、read、replace、write、test、finish，未注册命令和越权请求均不执行。每次 1–24 步，默认 12 步，累计 48 步。单条请求受服务 32 KiB 限制。输入和输出均视为不可信。使用固定动作协议，未向模型开放任意 shell。
- `stop ID` 请求暂停。等待模型时关闭流，已发出的云请求内容无法撤回。已开始的本地动作可以完成，检查 status 确认。测试只读挂载工作副本与运行时，不挂载真实项目、用户家目录或会话总线，禁网。测试服务限制为 256 MiB、1 核、48 个任务、30 秒。任意修改使测试结果失效。测试由模型编写时仍需独立核验，不能仅凭通过标记自动合并。
- `deliver` 仅在有修改、测试通过且模型完成时导出授权文件副本、changes.patch 和最小回执。拒绝覆盖已有交付。合入前应检查基线、执行 git apply --check 并复测。程序不会修改源项目、提交或推送。`archive ID` 将工作空间连同交付目录移动至 archive，不删除数据。
- 工作空间位于 `$XDG_STATE_HOME/baimo-agent/workspaces`，默认使用 `~/.local/state`。状态文件包含任务、源文件和反馈，目录限本人访问，未加密。不要把私密数据放入云端任务。仅运行受信项目的受限实验，沙箱不是完整的恶意代码隔离系统。

离线集成测试在构建后执行 `dbus-run-session -- python3 tests/workspace.py`。它启动临时 D-Bus 和本地模拟模型，真实执行沙箱测试，需可用的用户级 systemd。

## COSMIC 全局入口

在 COSMIC Launcher 输入 `ai` 或 `ai 如何查看磁盘占用`，按 Enter 打开白墨助手。检查问题、目标地址与模型后，在浮窗内按 Enter 或点击发送。搜索、打开和示例按钮只预填文字。Esc 关闭，停止保留已收文字，清空会取消当前请求。每次单独问答，不附带上一轮记录。

复用 [pop-launcher 插件发现与协议](https://github.com/pop-os/launcher/tree/4111617b7345134abe67332a7baa5ef12538f412) 和 [COSMIC Launcher 的图层方案](https://github.com/pop-os/cosmic-launcher/blob/dc4be6132f74bab898e855372243576a270ac80d/src/app.rs)。插件设置 isolate 和 history=false，草稿通过标准输入传递。敏感内容建议在打开浮窗后再输入，以免经过启动器。无需修改合成器或绑定新的全局按键。

安装需要 Rust stable、C/C++ 工具链、CMake、pkg-config、Wayland、xkbcommon、字体开发库、Python 3、systemd 用户会话及上述两个启动器。已在 Arch 系 COSMIC 1.12 上构建。安装脚本覆盖下列同名用户文件，保留模型配置，不自动启用服务。

```sh
./packaging/install.sh
install -d -m700 ~/.config/baimo-agent
# 在 ~/.config/baimo-agent/env 中按行填写环境变量，权限设为 0600
systemctl --user restart baimo-agent
~/.local/bin/baimo-overlay
```

插件安装后若旧启动器未重新扫描，重新登录并启动服务。需要每次登录启动时使用 `systemctl --user enable --now baimo-agent`。全局停止用 `systemctl --user disable --now baimo-agent`。卸载时移除 ~/.local/bin 下的 baimo-agent、baimo-workspace、baimo-overlay，~/.local/share/pop-launcher/plugins/baimo 下的 plugin.ron、baimo-launcher 和 ~/.config/systemd/user/baimo-agent.service，再执行 daemon-reload。

**经本地代理使用云模型**时，在服务配置中明确设置以下三项，将示例地址和模型名替换为实际值。必要时另设 BAIMO_API_KEY。不要把令牌提交到仓库。

```ini
BAIMO_BASE_URL=http://127.0.0.1:8080/v1
BAIMO_MODEL=your-cloud-model
BAIMO_CLOUD_GATEWAY=1
```

这会将回环代理标记为 Remote。直接连接远程 HTTPS 地址则需要 BAIMO_ALLOW_REMOTE=1。CLI 流式问答用 `printf '%s' '你好' | baimo-agent stream --allow-remote`，本地推理可省略授权参数。

## 本地试用

需要 Rust stable（2024 edition）、C 工具链、CMake 和 D-Bus 用户会话。在仓库根目录执行以下命令，第二个终端也进入本目录。

```sh
cargo build --locked
target/debug/baimo-agent serve
```

```sh
target/debug/baimo-agent status
```

未配置时显示 Disabled，问答会被拒绝。用 Ctrl+C 停止服务。如果已有提供 OpenAI Chat Completions 的本机推理服务，用实际模型名替换示例后重启。

```sh
BAIMO_BASE_URL=http://127.0.0.1:11434/v1 BAIMO_MODEL=your-model target/debug/baimo-agent serve
```

在第二个终端发送一条消息。提示词经标准输入传入，单条上限 32 KiB，最多两个并发请求。

```sh
printf '%s' '用一句话介绍 COSMIC' | target/debug/baimo-agent ask
```

## 接口和授权

会话总线名和接口均为 `io.github.baimocn.Agent1`，对象路径为 `/io/github/baimocn/Agent1`。Status() 返回版本和模式，Ask(s prompt, b allow_remote) 返回文本。Destination() 返回目标字符串和云端标记。OpenStream(s prompt, s target, b allow_remote) 重验目标与授权，返回独享 Unix 套接字描述符。每帧以大端 u32 标记 UTF-8 字节数，零长度为正常结束，提前 EOF 表示中断。关闭客户端即取消，无法撤回已发送内容。无工具调用。

| 模式 | 服务进程环境 | 调用规则 |
| --- | --- | --- |
| Disabled | 未设置 BAIMO_BASE_URL | 只读状态 |
| Loopback | 回环 IP 的 HTTP(S) 地址和 BAIMO_MODEL，未设置云端标记 | 可直接 ask |
| Remote | 显式云端网关或已允许的远程 HTTPS 地址 | 每次需 ask --allow-remote |

地址应包含 API 前缀（如 /v1），不带 /chat/completions、账号、查询串或片段。服务可通过 BAIMO_API_KEY 接收令牌。禁用 HTTP 代理和重定向，不使用通用 OPENAI_* 作为模型配置。只连接可信端点，回环地址上的代理仍可能转发到外部。

**信任边界**　同一会话总线中有访问权的程序均能调用 Ask 并自行传 true，可能消耗已配置账户的额度。布尔值表达调用方意图，不能证明用户亲自确认。多应用接入前需增加可信授权界面。环境变量不等同于密钥环，勿将令牌写入仓库。模型服务可能自行保存请求。仅使用可信服务，当前 SDK 会缓冲完整响应。

## 可选 systemd 用户服务

```sh
install -Dm755 target/debug/baimo-agent ~/.local/bin/baimo-agent
install -Dm644 packaging/baimo-agent.service ~/.config/systemd/user/baimo-agent.service
systemctl --user daemon-reload
systemctl --user start baimo-agent
~/.local/bin/baimo-agent status
```

可在权限为 0600 的 ~/.config/baimo-agent/env 中按行配置上述变量，修改后重启服务。手动 serve 和 systemd 二选一。停止并取消自启用 `systemctl --user disable --now baimo-agent`。卸载时仅移除上述手动安装的两个文件，再执行 daemon-reload。保留个人配置。

## 验证

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked
cargo clippy --locked --manifest-path ui/Cargo.toml --all-targets -- -D warnings
python3 tests/launcher.py
dbus-run-session -- python3 tests/session.py
```

最后一项使用隔离会话和 Python 标准库模拟 HTTP 服务，无需真实模型或令牌。覆盖默认关闭、远程拒绝、输入长度、中文往返、错误脱敏、重定向拒绝、跨字节中文流及取消断连。

## 许可

GPL-3.0-only。模型协议使用 [async-openai](https://github.com/64bit/async-openai)，会话通信使用 [zbus](https://github.com/dbus2/zbus)。各依赖遵循自身许可。

## W1.3 与 A1 独立桌面

在单显示器 COSMIC Wayland 会话中，安装 Sway、foot、wtype、grim、Bubblewrap、D-Bus、GTK4、gtk4-layer-shell、Python GObject 和 Pycairo。执行 `bash packaging/install-desktop.sh ../cosmic-files`，使用带 A1 的同级源码。专用 Files 安装到用户的白墨运行目录，日常文件管理器保持原样。

从 baimo-os 根目录执行以下示例。先核对模型和数据范围，云端会收到任务、目录元数据、读取内容和工具反馈。

```sh
id=$(printf '%s' '激活 manifests 标签，选中两个清单，新增 tests/test_inventory.py 核验格式，执行测试并总结' |
  baimo-workspace create . --read manifests/1.10.sha256 --read manifests/1.12.sha256 --new tests/test_inventory.py)
baimo-workspace desktop start "$id"
baimo-workspace desktop probe "$id"
baimo-workspace desktop observe "$id"
baimo-workspace desktop watch "$id" &
viewer=$!
target=$(baimo-workspace destination)
echo "$target"
# 确认目标后再执行
baimo-workspace run "$id" --target "$target" --allow-remote --desktop --steps 22
baimo-workspace diff "$id"
baimo-workspace deliver "$id"
baimo-workspace desktop close "$id"
wait "$viewer"
```

- 每个任务使用独立的无头 Sway、虚拟座席、总线和私有挂载。内层 /work 是授权草稿的只读投影。写入由 Rust 管理器校验并同步。probe 在内层用指针点击切换焦点并回读键入的固定文本。模型没有通用键鼠接口。
- watch 监听 COSMIC 工作区顺序，仅在第二个工作区激活时取帧。GTK 底层图层不注册普通任务窗口，不申请键盘焦点，鼠标穿透。其他普通窗口可遮挡它。没有工作区 2 时需先创建。多屏或坐标不明确时隐藏。图层跟随编号，切换时存在事件延迟，不能作为隐私隔离边界。
- 观察器可单独退出，任务继续。桌面服务最多运行 8 小时。关闭后重新 start 会重建视图并使原句柄失效。使用 stop 暂停推理，close 仅关闭桌面。单次 run 连续三次拒绝后暂停。
- 用 `python tests/desktop.py ID1 ID2` 检查两个运行中实例的隔离。用 `dbus-run-session -- bash tests/observer.sh ID` 验证已完成任务的观察器。此测试复用实际显示流，在临时 Sway 中模拟工作区事件。真机还需切换 1、2 检查图层可见性、底栏和焦点。
