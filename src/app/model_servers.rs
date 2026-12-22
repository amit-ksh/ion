//! Model servers for Ion Agent: a program on this computer, another machine on
//! the network, or a paid service. The daemon keeps the list and any key.
use waku_client::Command as Rpc;
use waku_client::model_servers::{ModelServer, ModelServerStatus, SecretText};

use super::*;

/// Free programs that run models on the user's own computer.
const PRESETS: [(&str, &str); 3] = [
    ("Ollama", "http://localhost:11434/v1"),
    ("LM Studio", "http://localhost:1234/v1"),
    ("llama.cpp", "http://localhost:8080/v1"),
];

pub(super) struct ModelServersUi {
    servers: Vec<ModelServerStatus>,
    loaded: bool,
    busy: bool,
    error: Option<String>,
    /// The server in the form; a new one has an ID nothing uses yet.
    editing: Option<Uuid>,
    name: Entity<TextInput>,
    url: Entity<TextInput>,
    key: Entity<TextInput>,
    models: Entity<TextInput>,
    context: Entity<TextInput>,
}
impl ModelServersUi {
    pub(super) fn new(window: &mut Window, cx: &mut App) -> Self {
        let mut input = |text: String| cx.new(|cx| TextInput::new(window, cx).placeholder(text));
        Self {
            servers: Vec::new(),
            loaded: false,
            busy: false,
            error: None,
            editing: None,
            name: input(tr!("model_servers.name_placeholder")),
            url: input("http://localhost:11434/v1".into()),
            models: input(tr!("model_servers.models_placeholder")),
            context: input("32768".into()),
            key: cx.new(|cx| {
                TextInput::new(window, cx)
                    .secure()
                    .placeholder(tr!("model_servers.key_placeholder"))
            }),
        }
    }
}

/// Model names as people list them: commas or lines.
fn read_models(text: &str) -> Vec<String> {
    text.split([',', '\n'])
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}
fn read_context(text: &str) -> Result<Option<u64>, String> {
    let text: String = text
        .chars()
        .filter(|c| !matches!(c, ',' | '_' | ' '))
        .collect();
    if text.is_empty() {
        return Ok(None);
    }
    text.parse()
        .map(Some)
        .map_err(|_| tr!("model_servers.context_invalid"))
}

impl Waku {
    pub(super) fn open_model_servers(&mut self, cx: &mut Context<Self>) {
        if !self.model_servers.loaded {
            self.model_server_request(Rpc::ListModelServers, cx);
        }
    }
    fn model_server_request(&mut self, command: Rpc, cx: &mut Context<Self>) {
        if self.model_servers.busy {
            return;
        }
        let change = !matches!(command, Rpc::ListModelServers);
        self.model_servers.busy = true;
        self.model_servers.error = None;
        let daemon = self.daemon.client();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { daemon.request(Uuid::nil(), Uuid::nil(), command) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let ui = &mut this.model_servers;
                ui.busy = false;
                match result {
                    Ok(waku_client::ResponsePayload::ModelServers { servers }) => {
                        ui.servers = servers;
                        ui.loaded = true;
                        if change {
                            ui.editing = None;
                            // The key field must not keep a secret on screen.
                            ui.key.update(cx, |input, cx| input.clear(cx));
                            this.refresh_provider_detection(Some(ProviderKind::Nebius));
                            this.refresh_provider_model_discovery(ProviderKind::Nebius);
                        }
                    }
                    Ok(_) => ui.error = Some(tr!("model_servers.failed")),
                    Err(error) => ui.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn edit_model_server(
        &mut self,
        server: Option<ModelServer>,
        preset: Option<(&str, &str)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ui = &mut self.model_servers;
        ui.error = None;
        ui.editing = Some(
            server
                .as_ref()
                .map_or_else(Uuid::new_v4, |server| server.id),
        );
        let (name, url) = preset.unwrap_or_default();
        let (name, url, models, context) = server.map_or_else(
            || {
                (
                    name.to_owned(),
                    url.to_owned(),
                    String::new(),
                    String::new(),
                )
            },
            |server| {
                (
                    server.name,
                    server.base_url,
                    server.models.join(", "),
                    server
                        .context_tokens
                        .map(|tokens| tokens.to_string())
                        .unwrap_or_default(),
                )
            },
        );
        for (input, text) in [
            (&ui.name, name),
            (&ui.url, url),
            (&ui.models, models),
            (&ui.context, context),
            (&ui.key, String::new()),
        ] {
            input.update(cx, |input, cx| input.set_content(text, cx));
        }
        let focus = ui.name.read(cx).focus();
        window.focus(&focus, cx);
        cx.notify();
    }
    fn save_model_server(&mut self, remove_key: bool, cx: &mut Context<Self>) {
        let ui = &self.model_servers;
        let Some(id) = ui.editing else {
            return;
        };
        let text = |input: &Entity<TextInput>| input.read(cx).content().trim().to_owned();
        let context_tokens = match read_context(&text(&ui.context)) {
            Ok(context) => context,
            Err(error) => {
                self.model_servers.error = Some(error);
                cx.notify();
                return;
            }
        };
        let key = text(&ui.key);
        let server = ModelServer {
            id,
            name: text(&ui.name),
            base_url: text(&ui.url),
            models: read_models(&text(&ui.models)),
            context_tokens,
            has_key: false,
        };
        let key = if remove_key {
            Some(SecretText(String::new()))
        } else {
            (!key.is_empty()).then_some(SecretText(key))
        };
        self.model_server_request(Rpc::SaveModelServer { server, key }, cx);
    }

    pub(super) fn render_model_servers(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::current(cx);
        let ui = &self.model_servers;
        let line = |text: String, color: Hsla| {
            div()
                .text_size(sp(12.5))
                .line_height(sp(17.0))
                .text_color(color)
                .child(SharedString::from(text))
        };
        let mut card = div()
            .w_full()
            .p(px(18.0))
            .rounded(px(12.0))
            .bg(theme.raised)
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(sp(14.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text)
                    .child(tr!("model_servers.title")),
            )
            .child(line(tr!("model_servers.description"), theme.text_secondary));
        for status in &ui.servers {
            let server = status.server.clone();
            let id = server.id;
            let (state, color) = match &status.error {
                Some(error) => (error.clone(), theme.danger),
                None => (
                    tr!(
                        "model_servers.offers",
                        models = status
                            .models
                            .iter()
                            .take(6)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    theme.text_secondary,
                ),
            };
            card = card.child(
                div()
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(theme.border)
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(line(server.name.clone(), theme.text))
                            .child(line(server.base_url.clone(), theme.text_tertiary))
                            .child(line(state, color)),
                    )
                    .child(self.control_button(
                        format!("model-server-edit-{id}"),
                        tr!("model_servers.edit"),
                        cx,
                        move |this, window, cx| {
                            this.edit_model_server(Some(server.clone()), None, window, cx)
                        },
                    ))
                    .child(self.control_button(
                        format!("model-server-remove-{id}"),
                        tr!("common.remove"),
                        cx,
                        move |this, _, cx| {
                            this.model_server_request(Rpc::RemoveModelServer { id }, cx)
                        },
                    )),
            );
        }
        if let Some(id) = ui.editing {
            let has_key = ui
                .servers
                .iter()
                .any(|status| status.server.id == id && status.server.has_key);
            for (label, input, field) in [
                (tr!("model_servers.name"), &ui.name, "name"),
                (tr!("model_servers.address"), &ui.url, "url"),
                (
                    if has_key {
                        tr!("model_servers.key_saved")
                    } else {
                        tr!("model_servers.key")
                    },
                    &ui.key,
                    "key",
                ),
                (tr!("model_servers.models"), &ui.models, "models"),
                (tr!("model_servers.context"), &ui.context, "context"),
            ] {
                card = card.child(line(label, theme.text_secondary)).child(
                    TextField::new(
                        SharedString::from(format!("model-server-{field}")),
                        input.clone(),
                    )
                    .w_full(),
                );
            }
            card = card.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(self.control_button(
                        "model-server-save",
                        if ui.busy {
                            tr!("model_servers.checking")
                        } else {
                            tr!("model_servers.save")
                        },
                        cx,
                        |this, _, cx| this.save_model_server(false, cx),
                    ))
                    .when(has_key, |row| {
                        row.child(self.control_button(
                            "model-server-key-remove",
                            tr!("model_servers.remove_key"),
                            cx,
                            |this, _, cx| this.save_model_server(true, cx),
                        ))
                    })
                    .child(self.control_button(
                        "model-server-cancel",
                        tr!("common.cancel"),
                        cx,
                        |this, _, cx| {
                            this.model_servers.editing = None;
                            this.model_servers.error = None;
                            this.model_servers
                                .key
                                .update(cx, |input, cx| input.clear(cx));
                            cx.notify();
                        },
                    )),
            );
        } else {
            let mut row = div().flex().flex_wrap().gap(px(8.0));
            for preset in PRESETS {
                row = row.child(self.control_button(
                    format!("model-server-add-{}", preset.0),
                    tr!("model_servers.add", name = preset.0),
                    cx,
                    move |this, window, cx| this.edit_model_server(None, Some(preset), window, cx),
                ));
            }
            row = row.child(self.control_button(
                "model-server-add",
                tr!("model_servers.add_other"),
                cx,
                |this, window, cx| this.edit_model_server(None, None, window, cx),
            ));
            if !ui.servers.is_empty() {
                row = row.child(self.control_button(
                    "model-server-check",
                    if ui.busy {
                        tr!("model_servers.checking")
                    } else {
                        tr!("model_servers.check")
                    },
                    cx,
                    |this, _, cx| this.model_server_request(Rpc::ListModelServers, cx),
                ));
            }
            card = card.child(row);
        }
        if let Some(error) = &ui.error {
            card = card.child(line(error.clone(), theme.danger));
        }
        card.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_names_and_sizes_read_the_way_people_type_them() {
        assert_eq!(read_models(" a:7b, org/b \n\n c,"), ["a:7b", "org/b", "c"]);
        assert!(read_models(" , \n").is_empty());
        assert_eq!(read_context("131,072"), Ok(Some(131_072)));
        assert_eq!(read_context(" "), Ok(None));
        assert!(read_context("128k").is_err());
    }
}
