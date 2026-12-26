//! A product out in the world, on the Agency page: is it up, what does it earn,
//! what do people say, and which posts wait for your yes. The daemon does the
//! asking; this shows one snapshot of what it knows.
use super::*;
use waku_client::outreach::*;

const POSTS_SHOWN: usize = 8;
const MENTIONS_SHOWN: usize = 6;

pub(in crate::app) struct ProductUi {
    product: Option<(Uuid, Product)>,
    loading: bool,
    busy: bool,
    error: Option<String>,
    settings: bool,
    more_mentions: bool,
    site: Entity<TextInput>,
    words: Entity<TextInput>,
    app_store: Entity<TextInput>,
    github: Entity<TextInput>,
    /// The channel being connected.
    connecting: Option<Channel>,
    address: Entity<TextInput>,
    secret: Entity<TextInput>,
    stripe: Entity<TextInput>,
    /// Drafts opened in the browser, waiting for "I posted it".
    opened: HashSet<(String, Channel)>,
}
impl ProductUi {
    pub(super) fn new(window: &mut Window, cx: &mut App) -> Self {
        let field = |hint: &'static str, window: &mut Window, cx: &mut App| {
            cx.new(|cx| TextInput::new(window, cx).placeholder(hint))
        };
        let hidden = |hint: &'static str, window: &mut Window, cx: &mut App| {
            cx.new(|cx| TextInput::new(window, cx).secure().placeholder(hint))
        };
        Self {
            product: None,
            loading: false,
            busy: false,
            error: None,
            settings: false,
            more_mentions: false,
            site: field("https://trailhead.app", window, cx),
            words: field("Trailhead app, trailhead.app", window, cx),
            app_store: field("389801252", window, cx),
            github: field("owner/name", window, cx),
            connecting: None,
            address: field("", window, cx),
            secret: hidden("", window, cx),
            stripe: hidden("rk_live_…", window, cx),
            opened: HashSet::new(),
        }
    }
    fn of(&self, project: Uuid) -> Option<&Product> {
        self.product
            .as_ref()
            .filter(|(id, _)| *id == project)
            .map(|(_, product)| product)
    }
}

fn posts_waiting(product: &Product) -> usize {
    product
        .posts
        .iter()
        .filter(|post| !post.waiting().is_empty())
        .count()
}
/// "€1,240" would need every currency's rules; the code never misleads.
fn money(amount: i64, currency: &str) -> String {
    let whole = matches!(currency, "jpy" | "krw" | "vnd" | "clp");
    let amount = if whole { amount * 100 } else { amount };
    let digits = (amount.abs() / 100).to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            text.push(',');
        }
        text.push(digit);
    }
    let sign = if amount < 0 { "−" } else { "" };
    format!("{sign}{text} {}", currency.to_uppercase())
}
fn compared(now: i64, before: i64) -> String {
    match before {
        0 => "in the last 30 days".into(),
        before => {
            let change = (now - before) as f64 / before.abs() as f64 * 100.0;
            format!("{change:+.0}% against the 30 days before").replace('-', "−")
        }
    }
}

impl Waku {
    /// Read what is known about the product on screen. Quiet when nothing
    /// changed, because it follows every change on the board.
    pub(in crate::app) fn refresh_product(&mut self, cx: &mut Context<Self>) {
        if self.control_ui.page != Some(Page::Agency) {
            return;
        }
        if let Some(project) = self.agency_on_screen().map(|agency| agency.project_id) {
            self.ask_product(project, OutreachRequest::Load, cx);
        }
    }

    /// Drafts can exist before launch; then they are worth showing.
    pub(super) fn has_posts(&self, project: Uuid) -> bool {
        self.control_ui
            .product
            .of(project)
            .is_some_and(|product| posts_waiting(product) > 0)
    }

    fn ask_product(&mut self, project: Uuid, request: OutreachRequest, cx: &mut Context<Self>) {
        let quiet = request == OutreachRequest::Load;
        let ui = &mut self.control_ui.product;
        if ui.busy || (quiet && ui.loading) {
            return;
        }
        if quiet {
            ui.loading = true;
        } else {
            ui.busy = true;
            ui.error = None;
            cx.notify();
        }
        let asked = request.clone();
        let client = self.daemon.client();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    client.request(
                        Uuid::nil(),
                        Uuid::nil(),
                        Rpc::Outreach {
                            project_id: project,
                            request,
                        },
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let ui = &mut this.control_ui.product;
                if quiet {
                    ui.loading = false;
                } else {
                    ui.busy = false;
                }
                match result {
                    Ok(ResponsePayload::Outreach { reply }) => {
                        ui.product = Some((reply.project_id, reply.product));
                        this.product_answered(&asked, reply.published, cx);
                    }
                    Ok(_) => {}
                    Err(error) if !quiet => ui.error = Some(format!("{error:#}")),
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn product_answered(
        &mut self,
        asked: &OutreachRequest,
        published: Option<Published>,
        cx: &mut Context<Self>,
    ) {
        match asked {
            OutreachRequest::Save { .. } => self.show_success_toast("Saved"),
            OutreachRequest::Connect { account } => {
                let ui = &mut self.control_ui.product;
                ui.connecting = None;
                ui.secret.update(cx, |input, cx| input.clear(cx));
                ui.address.update(cx, |input, cx| input.clear(cx));
                self.show_success_toast(format!("{} is connected", account.channel.label()));
            }
            OutreachRequest::ConnectRevenue { key } => {
                self.control_ui
                    .product
                    .stripe
                    .update(cx, |input, cx| input.clear(cx));
                if key.is_some() {
                    self.show_success_toast("Stripe is connected");
                }
            }
            OutreachRequest::Publish {
                sha256, channel, ..
            } => match published {
                Some(Published::Sent { url }) => {
                    self.show_success_toast(format!("Published on {}", channel.label()));
                    if let Some(url) = url {
                        cx.open_url(&url);
                    }
                }
                Some(Published::Open { url }) => {
                    self.control_ui
                        .product
                        .opened
                        .insert((sha256.clone(), *channel));
                    cx.open_url(&url);
                }
                None => {}
            },
            _ => {}
        }
    }

    fn open_product_settings(&mut self, project: Uuid, cx: &mut Context<Self>) {
        let settings = self
            .control_ui
            .product
            .of(project)
            .map(|product| product.settings.clone())
            .unwrap_or_default();
        let ui = &mut self.control_ui.product;
        ui.settings = !ui.settings;
        ui.error = None;
        for (input, text) in [
            (&ui.site, settings.site.unwrap_or_default()),
            (&ui.words, settings.words.join(", ")),
            (&ui.app_store, settings.app_store.unwrap_or_default()),
            (&ui.github, settings.github.unwrap_or_default()),
        ] {
            input.update(cx, |input, cx| input.set_content(text, cx));
        }
        cx.notify();
    }
    /// Show the two fields one channel needs, ready to type in.
    fn ask_for_channel(&mut self, channel: Channel, window: &mut Window, cx: &mut Context<Self>) {
        let ui = &mut self.control_ui.product;
        ui.connecting = Some(channel);
        let (address, secret) = channel.asks();
        for (input, hint) in [(&ui.address, address), (&ui.secret, secret)] {
            input.update(cx, |input, cx| {
                input.clear(cx);
                input.set_placeholder(hint, cx);
            });
        }
        let focus = ui.address.read(cx).focus();
        window.focus(&focus, cx);
        cx.notify();
    }
    fn save_product_settings(&mut self, project: Uuid, cx: &mut Context<Self>) {
        let ui = &self.control_ui.product;
        let read = |input: &Entity<TextInput>| {
            let text = input.read(cx).content().trim().to_owned();
            (!text.is_empty()).then_some(text)
        };
        let settings = ProductSettings {
            site: read(&ui.site),
            words: read(&ui.words)
                .unwrap_or_default()
                .split(',')
                .map(|word| word.trim().to_owned())
                .filter(|word| !word.is_empty())
                .collect(),
            app_store: read(&ui.app_store),
            github: read(&ui.github),
        };
        self.ask_product(project, OutreachRequest::Save { settings }, cx);
    }

    /// The product's numbers, drafts and feedback, once there is something to
    /// show or to set up.
    pub(super) fn render_product(
        &self,
        project: Uuid,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = &self.control_ui.product;
        let Some(product) = ui.of(project) else {
            return div().into_any_element();
        };
        let busy = ui.busy;
        let heading = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(
                div()
                    .flex_1()
                    .text_body()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text)
                    .child("Numbers, posts and feedback"),
            )
            .child(
                button(
                    "product-refresh",
                    if busy { "Looking…" } else { "Look now" },
                    Tone::Ghost,
                    theme,
                )
                .when(!busy, |button| {
                    button.on_activation(cx, move |this, _, cx| {
                        this.ask_product(project, OutreachRequest::Refresh, cx)
                    })
                }),
            )
            .child(
                button(
                    "product-settings",
                    if ui.settings {
                        "Close"
                    } else {
                        "Connect and follow"
                    },
                    Tone::Ghost,
                    theme,
                )
                .on_activation(cx, move |this, _, cx| {
                    this.open_product_settings(project, cx)
                }),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(heading)
            .children(ui.error.clone().map(|error| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.0))
                    .text_body()
                    .text_color(theme.danger)
                    .child(icon("icons/alert.svg", 13.0, theme.danger))
                    .child(SharedString::from(error))
            }))
            .child(self.render_product_numbers(product, theme))
            .when(ui.settings, |section| {
                section.child(self.render_product_settings(project, product, theme, cx))
            })
            .children(self.render_posts(project, product, theme, cx))
            .children(self.render_mentions(project, product, theme, cx))
            .into_any_element()
    }

    fn render_product_numbers(&self, product: &Product, theme: &Theme) -> AnyElement {
        let tile = |path: &'static str, color: Hsla, value: String, text: String| {
            div()
                .flex_1()
                .min_w(px(180.0))
                .px(px(14.0))
                .py(px(12.0))
                .rounded(radius::LARGE)
                .border_1()
                .border_color(theme.border)
                .bg(theme.raised)
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.0))
                        .text_title()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text)
                        .child(icon(path, 13.0, color))
                        .child(SharedString::from(value)),
                )
                .child(
                    div()
                        .text_meta()
                        .line_clamp(2)
                        .text_color(theme.text_tertiary)
                        .child(SharedString::from(text)),
                )
        };
        let quiet = theme.text_ghost;
        let now = unix_time();
        let site = match (&product.settings.site, &product.site) {
            (None, _) => tile(
                "icons/globe.svg",
                quiet,
                "Not online".into(),
                "Add its address to see if it is up".into(),
            ),
            (Some(site), None) => tile("icons/globe.svg", quiet, "Checking".into(), site.clone()),
            (Some(site), Some(status)) => {
                let since =
                    super::super::sidebar::format_time_ago(now.saturating_sub(status.since));
                if status.up {
                    tile(
                        "icons/check.svg",
                        theme.success,
                        "Up".into(),
                        format!("{site} answers in {} ms", status.millis),
                    )
                } else {
                    tile(
                        "icons/alert.svg",
                        theme.danger,
                        format!("Down for {since}"),
                        format!(
                            "{site}: {}",
                            status.detail.as_deref().unwrap_or("it does not answer")
                        ),
                    )
                }
            }
        };
        let revenue = match &product.revenue {
            Some(revenue) => tile(
                "icons/chart-column.svg",
                theme.accent,
                money(revenue.last, &revenue.currency),
                compared(revenue.last, revenue.before),
            ),
            None => tile(
                "icons/chart-column.svg",
                quiet,
                "No revenue yet".into(),
                "Connect Stripe to follow it".into(),
            ),
        };
        let said = match (product.mentions.len(), product.fresh) {
            (0, _) => tile(
                "icons/users.svg",
                quiet,
                "Nothing heard yet".into(),
                "Add names to follow what people say".into(),
            ),
            (_, 0) => tile(
                "icons/users.svg",
                theme.text_secondary,
                "Nothing new".into(),
                "You have read what people said".into(),
            ),
            (_, fresh) => tile(
                "icons/users.svg",
                theme.accent,
                format!("{fresh} new"),
                "Comments and reviews since you last looked".into(),
            ),
        };
        let waiting = posts_waiting(product);
        let posts = tile(
            "icons/megaphone.svg",
            if waiting > 0 { theme.accent } else { quiet },
            match waiting {
                0 => "No drafts".into(),
                1 => "1 draft".into(),
                count => format!("{count} drafts"),
            },
            if waiting > 0 {
                "Ready for you to publish".into()
            } else {
                "The writer's drafts appear here".into()
            },
        );
        div()
            .flex()
            .flex_wrap()
            .gap(px(10.0))
            .child(site)
            .child(revenue)
            .child(said)
            .child(posts)
            .into_any_element()
    }

    fn render_posts(
        &self,
        project: Uuid,
        product: &Product,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let mut rows = Vec::new();
        for post in product
            .posts
            .iter()
            .filter(|post| !post.waiting().is_empty())
            .take(POSTS_SHOWN)
        {
            let mut actions = Vec::new();
            for channel in post.waiting() {
                let key = format!("{}-{}", post.sha256, channel.label());
                let connected = product.channels.iter().any(|a| a.channel == channel);
                let opened = self
                    .control_ui
                    .product
                    .opened
                    .contains(&(post.sha256.clone(), channel));
                let length = post.text.chars().count();
                let too_long = channel.limit().is_some_and(|limit| length > limit);
                let (label, tone) = if opened {
                    (
                        format!("I posted it on {}", channel.label()),
                        Tone::Secondary,
                    )
                } else if connected {
                    (format!("Publish on {}", channel.label()), Tone::Primary)
                } else if channel.connects() && channel != Channel::Bluesky {
                    (format!("Connect {}", channel.label()), Tone::Secondary)
                } else {
                    (format!("Open in {}", channel.label()), Tone::Secondary)
                };
                let (file, sha256) = (post.file.clone(), post.sha256.clone());
                let needs = !connected && channel.connects() && channel != Channel::Bluesky;
                actions.push(
                    button(
                        SharedString::from(format!("post-{key}")),
                        label,
                        tone,
                        theme,
                    )
                    .h(px(28.0))
                    .when(too_long, |button| {
                        button.opacity(0.5).tooltip(Tooltip::text(format!(
                            "{length} characters; {} allows {}",
                            channel.label(),
                            channel.limit().unwrap_or_default()
                        )))
                    })
                    .when(!too_long, |button| {
                        button.on_activation(cx, move |this, window, cx| {
                            let (file, sha256) = (file.clone(), sha256.clone());
                            if needs {
                                if !this.control_ui.product.settings {
                                    this.open_product_settings(project, cx);
                                }
                                this.ask_for_channel(channel, window, cx);
                            } else if opened {
                                this.control_ui
                                    .product
                                    .opened
                                    .remove(&(sha256.clone(), channel));
                                this.ask_product(
                                    project,
                                    OutreachRequest::MarkSent {
                                        file,
                                        sha256,
                                        channel,
                                        url: None,
                                    },
                                    cx,
                                );
                            } else {
                                this.ask_product(
                                    project,
                                    OutreachRequest::Publish {
                                        file,
                                        sha256,
                                        channel,
                                    },
                                    cx,
                                );
                            }
                        })
                    })
                    .into_any_element(),
                );
            }
            let about = [post.when.clone(), Some(post.file.clone())]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
            rows.push(
                div()
                    .w_full()
                    .px(px(14.0))
                    .py(px(12.0))
                    .when(!rows.is_empty(), |row| {
                        row.border_t_1().border_color(theme.border)
                    })
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .text_body()
                    .line_height(sp(18.0))
                    .children(post.title.clone().map(|title| {
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text)
                            .child(SharedString::from(title))
                    }))
                    .child(
                        div()
                            .line_clamp(6)
                            .text_color(theme.text)
                            .child(SharedString::from(post.text.clone())),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(160.0))
                                    .truncate()
                                    .text_meta()
                                    .text_color(theme.text_tertiary)
                                    .child(SharedString::from(about)),
                            )
                            .children(actions),
                    ),
            );
        }
        (!rows.is_empty()).then(|| card(theme).children(rows).into_any_element())
    }

    fn render_mentions(
        &self,
        project: Uuid,
        product: &Product,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if product.mentions.is_empty() && product.problems.is_empty() {
            return None;
        }
        let all = self.control_ui.product.more_mentions;
        let shown = if all {
            product.mentions.len()
        } else {
            MENTIONS_SHOWN
        };
        let now = unix_time();
        let mut rows = Vec::new();
        for mention in product.mentions.iter().take(shown) {
            let url = mention.url.clone();
            let theme = *theme;
            let stars = mention
                .rating
                .map(|stars| format!(" · {stars} of 5 stars"))
                .unwrap_or_default();
            rows.push(
                div()
                    .id(SharedString::from(format!("mention-{}", mention.id)))
                    .tab_index(0)
                    .w_full()
                    .px(px(14.0))
                    .py(px(10.0))
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .rounded(radius::MEDIUM)
                    .cursor_default()
                    .text_body()
                    .line_height(sp(18.0))
                    .hover(|style| style.bg(theme.overlay))
                    .focus_visible(|style| style.border_color(theme.accent))
                    .on_activation(cx, move |_, _, cx| {
                        // Written by a stranger's service; only web pages open.
                        if url.starts_with("https://") {
                            cx.open_url(&url);
                        }
                    })
                    .child(
                        div()
                            .line_clamp(2)
                            .text_color(theme.text)
                            .child(SharedString::from(
                                mention
                                    .text
                                    .split_whitespace()
                                    .collect::<Vec<_>>()
                                    .join(" "),
                            )),
                    )
                    .child(div().text_meta().text_color(theme.text_tertiary).child(
                        SharedString::from(format!(
                            "{} on {}{stars} · {} ago",
                            mention.author,
                            mention.source,
                            super::super::sidebar::format_time_ago(now.saturating_sub(mention.at))
                        )),
                    )),
            );
        }
        let more = product.mentions.len() > MENTIONS_SHOWN;
        Some(
            card(theme)
                .p(px(4.0))
                .children(rows)
                .children(product.problems.iter().map(|problem| {
                    div()
                        .px(px(14.0))
                        .py(px(6.0))
                        .flex()
                        .items_center()
                        .gap(px(7.0))
                        .text_meta()
                        .text_color(theme.text_tertiary)
                        .child(icon("icons/info.svg", 11.0, theme.text_tertiary))
                        .child(SharedString::from(problem.clone()))
                }))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(4.0))
                        .when(more, |row| {
                            row.child(
                                button(
                                    "mentions-more",
                                    if all { "Show fewer" } else { "Show all" },
                                    Tone::Ghost,
                                    theme,
                                )
                                .on_activation(
                                    cx,
                                    |this, _, cx| {
                                        let ui = &mut this.control_ui.product;
                                        ui.more_mentions = !ui.more_mentions;
                                        cx.notify();
                                    },
                                ),
                            )
                        })
                        .when(product.fresh > 0, |row| {
                            row.child(
                                button("mentions-seen", "I have read them", Tone::Ghost, theme)
                                    .on_activation(cx, move |this, _, cx| {
                                        this.ask_product(project, OutreachRequest::Seen, cx)
                                    }),
                            )
                        }),
                )
                .into_any_element(),
        )
    }

    fn render_product_settings(
        &self,
        project: Uuid,
        product: &Product,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = &self.control_ui.product;
        let busy = ui.busy;
        let title = |text: &'static str| {
            div()
                .text_body()
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text)
                .child(text)
        };
        let hint = |text: &'static str| {
            div()
                .text_body()
                .line_height(sp(18.0))
                .text_color(theme.text_tertiary)
                .child(text)
        };
        let half = |field: Div| field.flex_1().min_w(px(380.0));
        let mut channels = div().flex().flex_wrap().gap(px(6.0));
        for channel in Channel::ALL
            .into_iter()
            .filter(|channel| channel.connects())
        {
            let account = product.channels.iter().find(|a| a.channel == channel);
            let connected = account.is_some();
            let label = account.map_or_else(
                || channel.label().to_owned(),
                |account| format!("{} · {}", channel.label(), account.name),
            );
            channels = channels.child(
                icon_label_button(
                    SharedString::from(format!("channel-{}", channel.label())),
                    if connected {
                        "icons/check.svg"
                    } else {
                        "icons/plus.svg"
                    },
                    label,
                    Tone::Secondary,
                    theme,
                )
                .h(px(30.0))
                .on_activation(cx, move |this, window, cx| {
                    if this.control_ui.product.connecting == Some(channel) {
                        this.control_ui.product.connecting = None;
                        cx.notify();
                    } else {
                        this.ask_for_channel(channel, window, cx);
                    }
                }),
            );
        }
        let connect = ui.connecting.map(|channel| {
            let connected = product.channels.iter().any(|a| a.channel == channel);
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(
                    TextField::new("channel-address", ui.address.clone())
                        .flex_1()
                        .min_w(px(220.0)),
                )
                .child(
                    TextField::new("channel-secret", ui.secret.clone())
                        .flex_1()
                        .min_w(px(220.0)),
                )
                .child(
                    button("channel-connect", "Connect", Tone::Primary, theme).when(
                        !busy,
                        |button| {
                            button.on_activation(cx, move |this, _, cx| {
                                let ui = &this.control_ui.product;
                                let account = ConnectChannel {
                                    channel,
                                    address: ui.address.read(cx).content().trim().to_owned(),
                                    secret: waku_client::model_servers::SecretText(
                                        ui.secret.read(cx).content().trim().to_owned(),
                                    ),
                                };
                                this.ask_product(project, OutreachRequest::Connect { account }, cx);
                            })
                        },
                    ),
                )
                .when(connected, |row| {
                    row.child(
                        button("channel-disconnect", "Disconnect", Tone::Ghost, theme)
                            .on_activation(cx, move |this, _, cx| {
                                this.control_ui.product.connecting = None;
                                this.ask_product(
                                    project,
                                    OutreachRequest::Disconnect { channel },
                                    cx,
                                )
                            }),
                    )
                })
        });
        let revenue = if product.revenue_connected {
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(hint("Stripe is connected with a key that can only read."))
                .child(
                    button("stripe-remove", "Disconnect", Tone::Ghost, theme).on_activation(
                        cx,
                        move |this, _, cx| {
                            this.ask_product(
                                project,
                                OutreachRequest::ConnectRevenue { key: None },
                                cx,
                            )
                        },
                    ),
                )
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(hint("In Stripe, make a restricted key that may only read Balance. Ion refuses keys that can move money."))
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(TextField::new("stripe-key", ui.stripe.clone()).flex_1())
                        .child(
                            button("stripe-connect", "Connect", Tone::Secondary, theme).when(
                                !busy,
                                |button| {
                                    button.on_activation(cx, move |this, _, cx| {
                                        let key = this
                                            .control_ui
                                            .product
                                            .stripe
                                            .read(cx)
                                            .content()
                                            .trim()
                                            .to_owned();
                                        this.ask_product(
                                            project,
                                            OutreachRequest::ConnectRevenue {
                                                key: Some(waku_client::model_servers::SecretText(
                                                    key,
                                                )),
                                            },
                                            cx,
                                        );
                                    })
                                },
                            ),
                        ),
                )
        };
        card(theme)
            .p(px(16.0))
            .gap(px(18.0))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(12.0))
                    .child(half(control_field("Its address", ui.site.clone(), "product-site")))
                    .child(half(control_field(
                        "Names to follow, separated by commas",
                        ui.words.clone(),
                        "product-words",
                    )))
                    .child(half(control_field(
                        "App Store number",
                        ui.app_store.clone(),
                        "product-store",
                    )))
                    .child(half(control_field(
                        "GitHub project",
                        ui.github.clone(),
                        "product-github",
                    ))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        button("product-save", "Save and look", Tone::Primary, theme).when(
                            !busy,
                            |button| {
                                button.on_activation(cx, move |this, _, cx| {
                                    this.save_product_settings(project, cx)
                                })
                            },
                        ),
                    )
                    .child(hint("Ion looks on Hacker News, Stack Overflow, the App Store and GitHub, and on Bluesky once it is connected.")),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(title("Where Ion may post for you"))
                    .child(hint("Each post still waits for your yes. Keys stay in this computer's vault. X, LinkedIn, Reddit, Hacker News and Product Hunt open in your browser with the text filled in."))
                    .child(channels)
                    .children(connect),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(title("Revenue"))
                    .child(revenue),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_and_change_read_at_a_glance() {
        assert_eq!(money(1_234_567, "eur"), "12,345 EUR");
        assert_eq!(money(-900, "usd"), "−9 USD");
        assert_eq!(money(1_200, "jpy"), "1,200 JPY");
        assert_eq!(compared(150, 100), "+50% against the 30 days before");
        assert_eq!(compared(50, 100), "−50% against the 30 days before");
        assert_eq!(compared(50, 0), "in the last 30 days");
    }
}
