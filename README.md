# Baimo Agent

[Baimo OS](https://github.com/baimocn/baimo-os) 的可选 Linux 用户会话服务。AI-0 提供 D-Bus、命令行、一次性文本问答和默认拒绝的权限规则。服务只接收调用者提交的文本，不读取桌面、文件、剪贴板或输入法历史，不执行模型输出。没有内置模型或自动下载。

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

会话总线名和接口均为 `io.github.baimocn.Agent1`，对象路径为 `/io/github/baimocn/Agent1`。Status() 返回版本和模式，Ask(s prompt, b allow_remote) 返回文本。AI-0 无流式输出和工具调用。

| 模式 | 服务进程环境 | 调用规则 |
| --- | --- | --- |
| Disabled | 未设置 BAIMO_BASE_URL | 只读状态 |
| Loopback | 回环 IP 的 HTTP(S) 地址和 BAIMO_MODEL | 可直接 ask |
| Remote | 非回环 HTTPS 地址、BAIMO_MODEL 和 BAIMO_ALLOW_REMOTE=1 | 每次需 ask --allow-remote |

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
dbus-run-session -- python3 tests/session.py
```

最后一项使用隔离会话和 Python 标准库模拟 HTTP 服务，无需真实模型或令牌。覆盖默认关闭、远程拒绝、输入长度、中文往返、错误脱敏和重定向拒绝。

## 许可

GPL-3.0-only。模型协议使用 [async-openai](https://github.com/64bit/async-openai)，会话通信使用 [zbus](https://github.com/dbus2/zbus)。各依赖遵循自身许可。
