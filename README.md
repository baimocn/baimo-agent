# Baimo Agent

[Baimo OS](https://github.com/baimocn/baimo-os) 的可选 Linux 用户会话服务。AI-1 接入 COSMIC Launcher 和 libcosmic 原生 Wayland 浮窗，支持单次流式问答、停止与复制。服务只接收调用者提交的文本，不读取桌面、文件、剪贴板或输入法历史，不执行模型输出。没有内置模型或自动下载。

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

插件安装后若旧启动器未重新扫描，重新登录并启动服务。需要每次登录启动时使用 `systemctl --user enable --now baimo-agent`。全局停止用 `systemctl --user disable --now baimo-agent`。卸载时移除 ~/.local/bin 下的 baimo-agent、baimo-overlay，~/.local/share/pop-launcher/plugins/baimo 下的 plugin.ron、baimo-launcher 和 ~/.config/systemd/user/baimo-agent.service，再执行 daemon-reload。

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
