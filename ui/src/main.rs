#[path = "../../src/ipc.rs"]
mod ipc;

use cosmic::{
    Element,
    app::{Core, Settings, Task},
    iced::{
        self, Length,
        futures::SinkExt,
        platform_specific::{
            runtime::wayland::layer_surface::SctkLayerSurfaceSettings,
            shell::commands::layer_surface::KeyboardInteractivity,
        },
        widget::{column, container, row},
        window,
    },
    surface::action::{LiveSettings, app_layer_shell},
    theme,
    widget::{button, scrollable, space, text, text_input},
};

fn main() -> iced::Result {
    let prompt = if std::env::args().nth(1).as_deref() == Some("--stdin") {
        use std::io::Read;
        let mut input = String::new();
        if std::io::stdin()
            .take(ipc::LIMIT as u64 + 1)
            .read_to_string(&mut input)
            .is_err()
            || input.len() > ipc::LIMIT
        {
            return Ok(());
        }
        input.trim().to_owned()
    } else {
        String::new()
    };
    cosmic::app::run::<Overlay>(
        Settings::default()
            .no_main_window(true)
            .exit_on_close(false)
            .default_text_size(16.),
        prompt,
    )
}

struct Overlay {
    core: Core,
    prompt: String,
    target: Option<(String, bool)>,
    answer: String,
    status: &'static str,
    job: Option<iced::task::Handle>,
    serial: u64,
}

#[derive(Clone, Debug)]
enum Msg {
    Target(Option<(String, bool)>),
    Input(String),
    Send,
    Text(u64, String),
    End(u64, bool),
    Stop,
    Copy,
    Close,
    Clear,
}

impl cosmic::Application for Overlay {
    const APP_ID: &'static str = "io.github.baimocn.Overlay";
    type Executor = cosmic::executor::single::Executor;
    type Flags = String;
    type Message = Msg;

    fn core(&self) -> &Core {
        &self.core
    }
    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }
    fn init(mut core: Core, prompt: String) -> (Self, Task<Msg>) {
        core.set_app_type(cosmic::core::AppType::System);
        let id = window::Id::unique();
        let layer = cosmic::surface::surface_task(app_layer_shell(
            |_: &Self| LiveSettings {
                padding: None,
                corners: None,
                blur: None,
            },
            move |_: &mut Self| SctkLayerSurfaceSettings {
                id,
                keyboard_interactivity: KeyboardInteractivity::Exclusive,
                namespace: "baimo-agent".into(),
                size: Some((Some(660), Some(420))),
                exclusive_zone: -1,
                ..Default::default()
            },
            None,
        ));
        let load = cosmic::task::future(async {
            let target = match ipc::proxy().await {
                Ok(p) => p
                    .call::<_, _, (String, bool)>("Destination", &())
                    .await
                    .ok(),
                Err(_) => None,
            };
            Msg::Target(target)
        });
        (
            Self {
                core,
                prompt,
                target: None,
                answer: String::new(),
                status: "正在连接…",
                job: None,
                serial: 0,
            },
            Task::batch([layer, load]),
        )
    }
    fn subscription(&self) -> iced::Subscription<Msg> {
        iced::event::listen_raw(|event, _, _| match event {
            iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                ..
            }) => Some(Msg::Close),
            _ => None,
        })
    }
    fn on_close_requested(&self, _: window::Id) -> Option<Msg> {
        Some(Msg::Close)
    }
    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Target(t) => {
                self.status = if t.is_some() {
                    "就绪"
                } else {
                    "请检查服务和模型配置"
                };
                self.target = t;
            }
            Msg::Input(s) => self.prompt = s,
            Msg::Send if self.job.is_none() && !self.prompt.trim().is_empty() => {
                let Some((target, cloud)) = self.target.clone() else {
                    return Task::none();
                };
                if self.prompt.len() > ipc::LIMIT {
                    self.status = "问题超过 32 KiB";
                    return Task::none();
                }
                self.answer.clear();
                self.status = "等待模型…";
                self.serial += 1;
                let n = self.serial;
                let prompt = self.prompt.clone();
                let events = iced::stream::channel(16, async move |mut tx| {
                    let result: anyhow::Result<()> = async {
                        let mut stream = ipc::stream(&prompt, &target, cloud).await?;
                        while let Some(s) = stream.next().await? {
                            tx.send(Msg::Text(n, s)).await?;
                        }
                        Ok(())
                    }
                    .await;
                    let _ = tx.send(Msg::End(n, result.is_ok())).await;
                });
                let (task, handle) = cosmic::task::stream(events).abortable();
                self.job = Some(handle);
                return task;
            }
            Msg::Text(n, s) if n == self.serial => {
                self.status = "正在生成…";
                self.answer.push_str(&s)
            }
            Msg::End(n, ok) if n == self.serial => {
                self.job = None;
                self.status = if ok {
                    "已完成"
                } else {
                    "响应中断，请检查模型或重新打开浮窗"
                };
            }
            Msg::Stop | Msg::Clear => {
                self.serial += 1;
                if let Some(job) = self.job.take() {
                    job.abort()
                }
                self.status = "已停止";
                if matches!(msg, Msg::Clear) {
                    self.prompt.clear();
                    self.answer.clear();
                    self.status = "就绪";
                }
            }
            Msg::Copy => {
                self.status = "已复制";
                return iced::clipboard::write(self.answer.clone());
            }
            Msg::Close => return iced::exit(),
            _ => {}
        }
        Task::none()
    }
    fn view(&self) -> Element<'_, Msg> {
        unreachable!("only the layer surface is used")
    }
    fn view_window(&self, _: window::Id) -> Element<'_, Msg> {
        let busy = self.job.is_some();
        let cloud = self.target.as_ref().is_some_and(|(_, c)| *c);
        let top = row![
            text::title3("白墨助手"),
            text::caption(if cloud {
                "云端"
            } else if self.target.is_some() {
                "回环"
            } else {
                ""
            }),
            space::horizontal(),
            text::caption(
                self.target
                    .as_ref()
                    .map(|(name, _)| name.as_str())
                    .unwrap_or("未连接")
            ),
            button::standard("关闭  Esc").on_press(Msg::Close)
        ]
        .align_y(iced::Alignment::Center)
        .spacing(14);
        let input = text_input::search_input("输入问题，按 Enter 发送", &self.prompt)
            .on_input(Msg::Input)
            .on_paste(Msg::Input)
            .on_submit(|_| Msg::Send)
            .always_active();
        let actions = row![
            text::caption(self.status),
            space::horizontal(),
            button::standard("清空").on_press(Msg::Clear),
            button::standard("复制")
                .on_press_maybe((!self.answer.is_empty() && !busy).then_some(Msg::Copy)),
            if busy {
                button::destructive("停止").on_press(Msg::Stop)
            } else {
                button::suggested(if cloud { "发送到云端" } else { "发送" }).on_press_maybe(
                    (self.target.is_some() && !self.prompt.trim().is_empty()).then_some(Msg::Send),
                )
            }
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center);
        let body = if self.answer.is_empty() {
            if busy {
                "模型正在处理问题，可随时停止。"
            } else if cloud {
                "按 Enter 或点击「发送到云端」后，仅将输入框文字通过上方网关发送给模型。不会附带文件、屏幕或剪贴板。"
            } else {
                "每次仅发送输入框内的文字。不会自动读取文件、屏幕或剪贴板。"
            }
        } else {
            &self.answer
        };
        let contents: Element<'_, Msg> = if self.answer.is_empty() && !busy && self.target.is_some()
        {
            column![
                text::heading(if cloud {
                    "发送前，请检查问题中是否有个人信息"
                } else {
                    "单次问答"
                }),
                text::body(body),
                space::vertical(),
                text::caption("试试这些问题，点击后可编辑"),
                row![
                    button::standard("解释概念")
                        .on_press(Msg::Input("请用一个生活中的例子解释 Wayland。".into())),
                    button::standard("翻译短句").on_press(Msg::Input(
                        "请翻译成自然的英语：我们明天下午三点见。".into()
                    )),
                    button::standard("写一条命令").on_press(Msg::Input(
                        "如何只读查看 Linux 的磁盘占用？请解释命令参数。".into()
                    ))
                ]
                .spacing(10)
            ]
            .spacing(12)
            .height(Length::Fill)
            .into()
        } else {
            scrollable(text::body(body).width(Length::Fill))
                .height(Length::Fill)
                .into()
        };
        let result = container(contents)
            .padding(16)
            .width(Length::Fill)
            .height(Length::Fill)
            .class(theme::Container::Card);
        container(column![top, input, result, actions].spacing(16))
            .padding(22)
            .width(Length::Fill)
            .height(Length::Fill)
            .class(theme::Container::Dialog(true))
            .into()
    }
}
