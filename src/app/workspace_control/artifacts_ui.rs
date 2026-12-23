//! Assets: what agents made and what a project already has, as pictures where
//! there is a picture. Documents come from the library, media stays in the
//! project folder. Listing, reading and scaling run on workers; a frame only
//! reads what is already in memory.
use super::*;
use crate::ui::parts::card as card_stock;
use std::hash::{Hash, Hasher};
use waku_client::assets::{AssetKind, ProjectAsset};

/// Large enough for a card on a dense screen, small enough to keep hundreds.
const THUMBNAIL: (u32, u32) = (720, 420);
/// Pictures kept in memory. Past this the cache starts over with what is shown.
const MAX_THUMBNAILS: usize = 240;
const MAX_VECTOR_BYTES: usize = 2 * 1024 * 1024;
const PICTURE_HEIGHT: f32 = 148.0;

/// What the type filter offers. A document is anything the library holds that
/// is not one of the media kinds.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Kind {
    Media(AssetKind),
    Document,
}
impl Kind {
    const ALL: [Self; 6] = [
        Self::Media(AssetKind::Image),
        Self::Media(AssetKind::Video),
        Self::Media(AssetKind::Audio),
        Self::Media(AssetKind::Model),
        Self::Media(AssetKind::Page),
        Self::Document,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Media(AssetKind::Image) => "Images",
            Self::Media(AssetKind::Video) => "Video",
            Self::Media(AssetKind::Audio) => "Audio",
            Self::Media(AssetKind::Model) => "3D",
            Self::Media(AssetKind::Page) => "Pages",
            Self::Document => "Documents",
        }
    }
    fn icon(self) -> &'static str {
        match self {
            Self::Media(AssetKind::Image) => "icons/image.svg",
            Self::Media(AssetKind::Video) => "icons/play.svg",
            Self::Media(AssetKind::Audio) => "icons/music.svg",
            Self::Media(AssetKind::Model) => "icons/package.svg",
            Self::Media(AssetKind::Page) => "icons/globe.svg",
            Self::Document => "icons/file.svg",
        }
    }
    fn of_document(format: &str) -> Self {
        AssetKind::of(&format!("document.{format}")).map_or(Self::Document, Self::Media)
    }
}

enum Thumbnail {
    Loading,
    Ready(Arc<gpui::RenderImage>),
    Vector(Arc<gpui::Image>),
    Missing,
}

pub(super) struct ArtifactsUi {
    search: Entity<TextInput>,
    project: Option<Uuid>,
    kind: Option<Kind>,
    key: u64,
    rows: Rc<Vec<Vec<Card>>>,
    list: ListState,
    scrollbar: Rc<ScrollbarState>,
    count: usize,
    media: Rc<HashMap<Uuid, Vec<ProjectAsset>>>,
    /// Grows whenever `media` is replaced.
    revision: u64,
    loading: bool,
    /// Some project had more files than one listing returns.
    more: bool,
    thumbnails: HashMap<String, Thumbnail>,
}

#[derive(Clone)]
enum Source {
    Document(Artifact),
    File { project: Uuid, asset: ProjectAsset },
}
#[derive(Clone)]
struct Card {
    source: Source,
    kind: Kind,
    name: String,
    /// The folder of a file, or the task a document came from.
    origin: String,
    project: String,
    bytes: Option<u64>,
    created_at: u64,
}
impl Card {
    fn key(&self) -> String {
        match &self.source {
            Source::Document(artifact) => artifact.id.to_string(),
            Source::File { project, asset } => {
                format!("{project}:{}:{}", asset.modified_at, asset.path)
            }
        }
    }
    fn request(&self) -> Rpc {
        match &self.source {
            Source::Document(artifact) => Rpc::ReadWorkspaceArtifact { id: artifact.id },
            Source::File { project, asset } => Rpc::ReadProjectAsset {
                project_id: *project,
                path: asset.path.clone(),
            },
        }
    }
}

impl ArtifactsUi {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        Self {
            search: cx.new(|cx| TextInput::new(window, cx).placeholder("Search assets")),
            project: None,
            kind: None,
            key: 0,
            rows: Rc::new(vec![]),
            list: ListState::new(0, ListAlignment::Top, px(250.0)),
            scrollbar: ScrollbarState::new(),
            count: 0,
            media: Rc::default(),
            revision: 0,
            loading: false,
            more: false,
            thumbnails: HashMap::new(),
        }
    }
    fn filtered(&self, query: &str) -> bool {
        !query.is_empty() || self.project.is_some() || self.kind.is_some()
    }
}
impl ControlUi {
    pub(in crate::app) fn artifact_search(&self) -> Entity<TextInput> {
        self.artifacts.search.clone()
    }
    pub(in crate::app) fn invalidate_artifact_labels(&mut self) {
        self.artifacts.key = 0;
    }
}

/// Documents and media as one list, newest first. A file that the library
/// already holds in exactly that state is listed once, as the document.
fn cards(
    documents: impl Iterator<Item = Artifact>,
    media: &HashMap<Uuid, Vec<ProjectAsset>>,
    projects: &HashMap<Uuid, String>,
    tasks: &HashMap<Uuid, String>,
) -> Vec<Card> {
    let mut held = HashMap::<(Uuid, String), u64>::new();
    let mut cards = Vec::new();
    for artifact in documents {
        let source = artifact
            .evidence
            .as_ref()
            .and_then(|evidence| evidence.producer.source_path.as_ref());
        if let (Some(project), Some(path)) = (artifact.project_id, source) {
            let saved = held.entry((project, path.replace('\\', "/"))).or_default();
            *saved = (*saved).max(artifact.created_at);
        }
        cards.push(Card {
            kind: Kind::of_document(&artifact.format),
            name: artifact.name.clone(),
            origin: artifact
                .task_id
                .and_then(|id| tasks.get(&id).cloned())
                .unwrap_or_else(|| "Agent document".into()),
            project: artifact
                .project_id
                .and_then(|id| projects.get(&id).cloned())
                .unwrap_or_else(|| "Workspace".into()),
            bytes: artifact.evidence.as_ref().map(|evidence| evidence.bytes),
            created_at: artifact.created_at,
            source: Source::Document(artifact),
        });
    }
    for (project, assets) in media {
        let Some(project_name) = projects.get(project) else {
            continue;
        };
        for asset in assets {
            if held
                .get(&(*project, asset.path.clone()))
                .is_some_and(|saved| *saved >= asset.modified_at)
            {
                continue;
            }
            let (folder, name) = asset.path.rsplit_once('/').unwrap_or(("", &asset.path));
            cards.push(Card {
                kind: Kind::Media(asset.kind),
                name: name.to_owned(),
                origin: if folder.is_empty() {
                    "Project folder".into()
                } else {
                    folder.to_owned()
                },
                project: project_name.clone(),
                bytes: Some(asset.bytes),
                created_at: asset.modified_at,
                source: Source::File {
                    project: *project,
                    asset: asset.clone(),
                },
            });
        }
    }
    cards.sort_by(|a, b| (b.created_at, &a.name, a.key()).cmp(&(a.created_at, &b.name, b.key())));
    cards
}

/// Scale a picture down on a worker, so a 40-megapixel photo costs a card's
/// worth of memory.
fn thumbnail(name: &str, bytes: Vec<u8>) -> anyhow::Result<Thumbnail> {
    if name.to_ascii_lowercase().ends_with(".svg") {
        anyhow::ensure!(bytes.len() <= MAX_VECTOR_BYTES, "too large to draw");
        return Ok(Thumbnail::Vector(Arc::new(gpui::Image::from_bytes(
            gpui::ImageFormat::Svg,
            bytes,
        ))));
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(20_000);
    limits.max_image_height = Some(20_000);
    limits.max_alloc = Some(512 * 1024 * 1024);
    reader.limits(limits);
    let picture = reader.decode()?;
    let picture = if picture.width() > THUMBNAIL.0 || picture.height() > THUMBNAIL.1 {
        picture.thumbnail(THUMBNAIL.0, THUMBNAIL.1)
    } else {
        picture
    };
    let mut pixels = picture.into_rgba8();
    // GPUI's textures are BGRA.
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Ok(Thumbnail::Ready(Arc::new(gpui::RenderImage::new(vec![
        image::Frame::new(pixels),
    ]))))
}

impl Waku {
    /// List every open project's media again. Runs when the page opens and on
    /// refresh, never from a frame.
    pub(in crate::app) fn refresh_assets(&mut self, cx: &mut Context<Self>) {
        let ui = &mut self.control_ui.artifacts;
        if ui.loading {
            return;
        }
        ui.loading = true;
        let projects: Vec<Uuid> = self
            .state
            .projects
            .iter()
            .filter(|project| !project.is_projectless())
            .map(|project| project.id)
            .collect();
        let client = self.daemon.client();
        cx.spawn(async move |this, cx| {
            let (media, more) = cx
                .background_executor()
                .spawn(async move {
                    smol::unblock(move || {
                        let mut media = HashMap::new();
                        let mut any_more = false;
                        for project_id in projects {
                            // One folder that is gone must not hide the others.
                            if let Ok(ResponsePayload::ProjectAssets { assets, more }) = client
                                .request(
                                    Uuid::nil(),
                                    Uuid::nil(),
                                    Rpc::ListProjectAssets { project_id },
                                )
                            {
                                any_more |= more;
                                media.insert(project_id, assets);
                            }
                        }
                        (media, any_more)
                    })
                    .await
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let ui = &mut this.control_ui.artifacts;
                ui.loading = false;
                ui.more = more;
                if *ui.media != media {
                    ui.media = Rc::new(media);
                    ui.revision += 1;
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The picture for a visible card. The first miss starts one worker.
    fn asset_thumbnail(&mut self, card: &Card, cx: &mut Context<Self>) -> Option<gpui::Img> {
        if card.kind != Kind::Media(AssetKind::Image) {
            return None;
        }
        let key = card.key();
        let ui = &mut self.control_ui.artifacts;
        match ui.thumbnails.get(&key) {
            Some(Thumbnail::Ready(picture)) => return Some(gpui::img(picture.clone())),
            Some(Thumbnail::Vector(picture)) => return Some(gpui::img(picture.clone())),
            Some(Thumbnail::Loading | Thumbnail::Missing) => return None,
            None => {}
        }
        if ui.thumbnails.len() >= MAX_THUMBNAILS {
            for (_, old) in ui.thumbnails.drain() {
                if let Thumbnail::Ready(picture) = old {
                    cx.drop_image(picture, None);
                }
            }
        }
        ui.thumbnails.insert(key.clone(), Thumbnail::Loading);
        let request = card.request();
        let name = match &card.source {
            Source::Document(artifact) => format!("{}.{}", artifact.name, artifact.format),
            Source::File { asset, .. } => asset.path.clone(),
        };
        let client = self.daemon.client();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    smol::unblock(move || -> anyhow::Result<_> {
                        let ResponsePayload::BlobData { bytes } =
                            client.request(Uuid::nil(), Uuid::nil(), request)?
                        else {
                            anyhow::bail!("Unexpected asset response");
                        };
                        thumbnail(&name, bytes)
                    })
                    .await
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.control_ui
                    .artifacts
                    .thumbnails
                    .insert(key, result.unwrap_or(Thumbnail::Missing));
                cx.notify();
            });
        })
        .detach();
        None
    }

    fn open_asset(&mut self, card: &Card, window: &mut Window, cx: &mut Context<Self>) {
        let (project, asset) = match &card.source {
            Source::Document(artifact) if card.kind != Kind::Media(AssetKind::Image) => {
                self.open_document_preview(artifact.clone(), window, cx);
                return;
            }
            Source::Document(_) => return self.open_asset_picture(card, window, cx),
            Source::File { project, asset } => (*project, asset.clone()),
        };
        if asset.kind == AssetKind::Image {
            return self.open_asset_picture(card, window, cx);
        }
        let Some(path) = self.asset_path(project, &asset) else {
            return;
        };
        // The side panel's browser plays media and shows pages. A 3D file
        // belongs to the app that made it.
        let browser = cfg!(any(target_os = "macos", target_os = "windows"));
        match url::Url::from_file_path(&path) {
            Ok(address) if browser && asset.kind != AssetKind::Model => {
                self.open_address_in_right_panel(address.into(), window, cx)
            }
            _ => crate::platform::open_with_default_app(&path, cx),
        }
    }

    /// Where a listed file is on this computer, or a word about why not.
    fn asset_path(&mut self, project: Uuid, asset: &ProjectAsset) -> Option<PathBuf> {
        if self.daemon.is_remote() {
            self.show_toast(tr!("errors.remote_host_path"));
            return None;
        }
        let project = self.state.projects.iter().find(|it| it.id == project)?;
        Some(
            asset
                .path
                .split('/')
                .fold(project.path.clone(), |path, part| path.join(part)),
        )
    }

    fn open_asset_picture(&mut self, card: &Card, window: &mut Window, cx: &mut Context<Self>) {
        let name = match &card.source {
            Source::Document(artifact) => format!("document.{}", artifact.format),
            Source::File { asset, .. } => asset.path.clone(),
        };
        let Some(format) = super::super::image_preview::image_format_for_name(&name) else {
            return;
        };
        let title = SharedString::from(card.name.clone());
        let request = card.request();
        let client = self.daemon.client();
        let window_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    smol::unblock(move || {
                        match client.request(Uuid::nil(), Uuid::nil(), request)? {
                            ResponsePayload::BlobData { bytes } => {
                                Ok(Arc::new(gpui::Image::from_bytes(format, bytes)))
                            }
                            _ => anyhow::bail!("Unexpected asset response"),
                        }
                    })
                    .await
                })
                .await;
            let _ = window_handle.update(cx, |_, window, cx| {
                this.update(cx, |this, cx| match result {
                    Ok(picture) => this.open_image_preview(picture, title, window, cx),
                    Err(error) => {
                        this.show_toast(error.to_string());
                        cx.notify();
                    }
                })
            });
        })
        .detach();
    }

    /// Start a new task in the asset's project with the file mentioned.
    fn use_asset(
        &mut self,
        project: Uuid,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings_page = None;
        self.control_ui.page = None;
        self.create_session_for(project, self.state.last_provider, cx);
        let mention = format!("@{path} ");
        self.composer.update(cx, |input, cx| {
            let draft = input.content(cx).trim().to_owned();
            if !draft.contains(mention.trim()) {
                let text = if draft.is_empty() {
                    mention
                } else {
                    format!("{draft} {mention}")
                };
                input.set_content(text, cx);
            }
        });
        let focus = self.composer_focus(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn asset_filter(&self, by_kind: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::workspace(cx);
        let ui = &self.control_ui.artifacts;
        let label = if by_kind {
            ui.kind.map_or("All types", Kind::label).to_owned()
        } else {
            ui.project
                .and_then(|id| self.state.projects.iter().find(|p| p.id == id))
                .map_or_else(|| "All projects".to_owned(), |p| p.name.clone())
        };
        let id = if by_kind {
            "asset-filter-type"
        } else {
            "asset-filter-project"
        };
        let menu = self.menu_handle(id, cx);
        let weak = cx.entity().downgrade();
        dropdown_menu(
            self.control_button(id, label, cx, |_, _, _| {}).child(icon(
                "icons/chevron-down.svg",
                12.0,
                theme.text_secondary,
            )),
            SharedString::from(id),
            &menu,
            MenuAlign::BelowLeft,
            move |cx| {
                let Some(entity) = weak.upgrade() else {
                    return vec![];
                };
                let this = entity.read(cx);
                let ui = &this.control_ui.artifacts;
                let choose =
                    |label: String, selected: bool, apply: Rc<dyn Fn(&mut ArtifactsUi)>| {
                        let weak = weak.clone();
                        MenuItem::new(label, move |_, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                apply(&mut this.control_ui.artifacts);
                                cx.notify();
                            });
                        })
                        .selected(selected)
                    };
                if by_kind {
                    let mut items = vec![choose(
                        "All types".into(),
                        ui.kind.is_none(),
                        Rc::new(|ui| ui.kind = None),
                    )];
                    items.extend(Kind::ALL.map(|kind| {
                        choose(
                            kind.label().into(),
                            ui.kind == Some(kind),
                            Rc::new(move |ui| ui.kind = Some(kind)),
                        )
                        .icon(kind.icon())
                    }));
                    items.into_iter().map(Into::into).collect()
                } else {
                    let mut items = vec![choose(
                        "All projects".into(),
                        ui.project.is_none(),
                        Rc::new(|ui| ui.project = None),
                    )];
                    items.extend(this.state.projects.iter().map(|project| {
                        let id = project.id;
                        choose(
                            project.name.clone(),
                            ui.project == Some(id),
                            Rc::new(move |ui| ui.project = Some(id)),
                        )
                    }));
                    items.into_iter().map(Into::into).collect()
                }
            },
        )
        .into_any_element()
    }

    pub(super) fn render_artifacts_page(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::workspace(cx);
        let width = f32::from(window.viewport_size().width)
            - self.sidebar_rendered_width
            - self.right_panel_rendered_width
            - 56.0;
        let columns = ((width + 16.0) / 276.0).floor().clamp(1.0, 5.0) as usize;
        let ui = &self.control_ui.artifacts;
        let query = ui.search.read(cx).content().trim().to_lowercase();
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        (
            self.control_ui.snapshot.revision,
            ui.revision,
            ui.project,
            ui.kind,
            &query,
            columns,
        )
            .hash(&mut hash);
        self.state.projects.len().hash(&mut hash);
        self.state.sessions.len().hash(&mut hash);
        let key = hash.finish();
        if key != ui.key {
            let projects = self
                .state
                .projects
                .iter()
                .map(|p| (p.id, p.name.clone()))
                .collect::<HashMap<_, _>>();
            let tasks = self
                .state
                .sessions
                .iter()
                .map(|s| (s.id, s.title.clone()))
                .collect::<HashMap<_, _>>();
            let documents =
                self.control_ui
                    .snapshot
                    .records
                    .iter()
                    .filter_map(|record| match record {
                        ControlRecord::Artifact(artifact) => Some(artifact.clone()),
                        _ => None,
                    });
            let mut cards = cards(documents, &ui.media, &projects, &tasks);
            cards.retain(|card| {
                let project = match &card.source {
                    Source::Document(artifact) => artifact.project_id,
                    Source::File { project, .. } => Some(*project),
                };
                ui.project.is_none_or(|id| project == Some(id))
                    && ui.kind.is_none_or(|kind| card.kind == kind)
                    && (query.is_empty()
                        || card.name.to_lowercase().contains(&query)
                        || card.origin.to_lowercase().contains(&query))
            });
            let ui = &mut self.control_ui.artifacts;
            ui.count = cards.len();
            ui.rows = Rc::new(cards.chunks(columns).map(|row| row.to_vec()).collect());
            ui.list.reset(ui.rows.len());
            ui.key = key;
        }
        let ui = &self.control_ui.artifacts;
        let filtered = ui.filtered(&query);
        let filters = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(
                div().min_w(px(200.0)).max_w(px(340.0)).flex_1().child(
                    TextField::new("artifact-search", ui.search.clone())
                        .icon("icons/search.svg", 14.0)
                        .toolbar()
                        .w_full(),
                ),
            )
            .child(self.asset_filter(true, cx))
            .child(self.asset_filter(false, cx))
            .when(filtered, |row| {
                row.child(self.control_button_tone(
                    "artifact-clear-filters",
                    "Clear",
                    Tone::Ghost,
                    cx,
                    |this, _, cx| {
                        let ui = &mut this.control_ui.artifacts;
                        ui.project = None;
                        ui.kind = None;
                        ui.search.update(cx, |input, cx| input.clear(cx));
                        cx.notify();
                    },
                ))
            })
            .child(
                div()
                    .ml_auto()
                    .text_body()
                    .text_color(theme.text_secondary)
                    .child(match (ui.count, ui.more) {
                        (1, false) => "1 asset".to_owned(),
                        (count, false) => format!("{count} assets"),
                        (count, true) => format!("{count} newest assets"),
                    }),
            );
        let weak = cx.entity().downgrade();
        let rows = ui.rows.clone();
        let content = if ui.count == 0 {
            let (title, detail) = if ui.loading {
                ("Looking through your projects…", "")
            } else if filtered {
                ("No assets match", "Try another word, type or project.")
            } else {
                (
                    "No assets yet",
                    "Images, video, audio, 3D files and pages from your projects appear here, with the documents your agents make.",
                )
            };
            div()
                .flex_1()
                .min_h_0()
                .child(empty_state("icons/image.svg", title, detail, &theme))
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_h_0()
                .relative()
                .child(
                    list(ui.list.clone(), move |index, _, cx| {
                        weak.upgrade()
                            .map(|entity| {
                                entity.update(cx, |this, cx| {
                                    let mut row =
                                        div().w_full().min_w_0().flex().gap(px(16.0)).pb(px(16.0));
                                    for card in &rows[index] {
                                        row = row.child(this.render_asset_card(card, cx));
                                    }
                                    for _ in rows[index].len()..columns {
                                        row = row.child(div().flex_1().min_w_0());
                                    }
                                    row.into_any_element()
                                })
                            })
                            .unwrap_or_else(|| div().into_any_element())
                    })
                    .size_full(),
                )
                .child(scrollbar::vertical(&ui.list, &ui.scrollbar))
                .into_any_element()
        };
        div()
            .id("artifact-library")
            .track_focus(&self.control_ui.focus)
            .tab_group()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .px(px(28.0))
            .py(px(16.0))
            .child(
                div()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .child(self.render_workspace_header(Page::Artifacts, cx))
                    .child(filters)
                    .child(content),
            )
            .into_any_element()
    }

    fn render_asset_card(&mut self, card: &Card, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::workspace(cx);
        let key = card.key();
        let picture = self.asset_thumbnail(card, cx);
        let age =
            super::super::sidebar::format_time_ago(unix_time().saturating_sub(card.created_at));
        let mut facts = vec![single_line(&card.project)];
        facts.extend(card.bytes.map(super::super::skills_page::format_bytes));
        facts.push(age);
        let format = match &card.source {
            Source::Document(artifact) => artifact.format.to_uppercase(),
            Source::File { asset, .. } => asset
                .path
                .rsplit('.')
                .next()
                .unwrap_or_default()
                .to_uppercase(),
        };
        let action = |id: &str, path: &'static str, label: &'static str| {
            icon_label_button(
                SharedString::from(format!("asset-{id}-{key}")),
                path,
                "",
                Tone::Ghost,
                &theme,
            )
            .size(px(28.0))
            .px_0()
            .tooltip(Tooltip::text(label))
        };
        let mut actions = div().flex_none().flex().items_center().gap(px(2.0));
        match &card.source {
            Source::Document(artifact) => {
                if artifact.format.eq_ignore_ascii_case("html") && artifact.evidence.is_some() {
                    let publish = artifact.clone();
                    actions = actions.child(
                        action("publish", "icons/cloud-upload.svg", "Deploy")
                            .on_activation(cx, move |this, _, cx| {
                                this.open_artifact_hosting(publish.clone(), cx)
                            }),
                    );
                }
                let export = ControlRecord::Artifact(artifact.clone());
                actions = actions.child(
                    action("export", "icons/download.svg", "Save copy")
                        .on_activation(cx, move |this, _, cx| {
                            this.export_control_artifact(export.clone(), cx)
                        }),
                );
            }
            Source::File { project, asset } => {
                let (id, shown) = (*project, asset.clone());
                actions = actions.child(
                    action("folder", "icons/folder.svg", "Show in folder").on_activation(
                        cx,
                        move |this, _, cx| {
                            if let Some(path) = this.asset_path(id, &shown) {
                                crate::platform::reveal_in_file_manager(&path, cx);
                            }
                            cx.notify();
                        },
                    ),
                );
                let path = asset.path.clone();
                actions = actions.child(
                    action("use", "icons/compose.svg", "Use in a new task")
                        .on_activation(cx, move |this, window, cx| {
                            this.use_asset(id, &path, window, cx)
                        }),
                );
            }
        }
        let opened = card.clone();
        card_stock(&theme)
            .id(SharedString::from(format!("asset-{key}")))
            .flex_1()
            .min_w_0()
            .tab_index(0)
            .cursor_default()
            .hover(|style| style.border_color(theme.border_strong))
            .focus_visible(|style| style.border_color(theme.accent))
            .on_activation(cx, move |this, window, cx| {
                this.open_asset(&opened, window, cx)
            })
            .child(
                div()
                    .h(px(PICTURE_HEIGHT))
                    .w_full()
                    .flex_none()
                    .overflow_hidden()
                    .rounded_t(radius::inside(radius::LARGE))
                    .bg(theme.inset)
                    .border_b_1()
                    .border_color(theme.border)
                    .flex()
                    .items_center()
                    .justify_center()
                    .map(|frame| match picture {
                        // A margin all round, so any shape sits like a print
                        // in a frame instead of touching two sides.
                        Some(picture) => frame.p(px(12.0)).child(
                            picture
                                .size_full()
                                .object_fit(gpui::ObjectFit::Contain)
                                .rounded(radius::MARK),
                        ),
                        None => frame
                            .flex_col()
                            .gap(px(8.0))
                            .child(icon(card.kind.icon(), 26.0, theme.text_tertiary))
                            .child(
                                div()
                                    .font_family(crate::md::render::MONO_FAMILY)
                                    .text_meta()
                                    .text_color(theme.text_tertiary)
                                    .child(format),
                            ),
                    }),
            )
            .child(
                div()
                    .pl(px(14.0))
                    .pr(px(8.0))
                    .py(px(10.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .truncate()
                                    .text_title()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text)
                                    .child(single_line(&card.name)),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_meta()
                                    .text_color(theme.text_secondary)
                                    .child(single_line(&card.origin)),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_meta()
                                    .text_color(theme.text_tertiary)
                                    .child(facts.join(" · ")),
                            ),
                    )
                    .child(actions),
            )
            .into_any_element()
    }
}

/// Task titles can hold line breaks; a card line shows them as one line.
fn single_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(name: &str, project: Uuid, source: Option<&str>, created_at: u64) -> Artifact {
        let format = name.rsplit('.').next().unwrap().to_owned();
        Artifact {
            id: Uuid::new_v4(),
            name: name.into(),
            project_id: Some(project),
            task_id: None,
            reference: String::new(),
            format,
            created_at,
            evidence: Some(ArtifactEvidence::from_bytes(
                b"x",
                ArtifactProvenance {
                    source_path: source.map(str::to_owned),
                    ..Default::default()
                },
            )),
        }
    }
    fn file(path: &str, modified_at: u64) -> ProjectAsset {
        ProjectAsset {
            path: path.into(),
            kind: AssetKind::of(path).unwrap(),
            bytes: 10,
            modified_at,
        }
    }

    #[test]
    fn documents_and_files_become_one_list_without_doubles() {
        let project = Uuid::new_v4();
        let documents = vec![
            document("page.html", project, Some(r"site\page.html"), 50),
            document("old.html", project, Some("site/old.html"), 10),
            document("notes.md", project, None, 30),
        ];
        let media = HashMap::from([
            (
                project,
                vec![
                    file("site/page.html", 50),
                    file("site/old.html", 90),
                    file("hero.png", 70),
                ],
            ),
            (Uuid::new_v4(), vec![file("closed-project.png", 99)]),
        ]);
        let projects = HashMap::from([(project, "trailhead".to_owned())]);
        let cards = cards(documents.into_iter(), &media, &projects, &HashMap::new());
        let names: Vec<_> = cards.iter().map(|card| card.name.as_str()).collect();
        assert_eq!(
            names,
            ["old.html", "hero.png", "page.html", "notes.md", "old.html"]
        );
        assert_eq!(cards[1].origin, "Project folder");
        assert_eq!(cards[1].kind, Kind::Media(AssetKind::Image));
        assert_eq!(cards[3].kind, Kind::Document);
    }

    #[test]
    fn pictures_shrink_to_a_cards_size_and_bad_files_are_refused() {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(1600, 900, image::Rgba([200, 10, 20, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let Thumbnail::Ready(picture) = thumbnail("hero.png", png).unwrap() else {
            panic!("a picture")
        };
        let size = picture.size(0);
        assert!(size.width.0 <= THUMBNAIL.0 as i32 && size.height.0 <= THUMBNAIL.1 as i32);
        assert_eq!(&picture.as_bytes(0).unwrap()[..4], [20, 10, 200, 255]);
        assert!(thumbnail("hero.png", b"not a picture".to_vec()).is_err());
        assert!(matches!(
            thumbnail("mark.SVG", b"<svg/>".to_vec()),
            Ok(Thumbnail::Vector(_))
        ));
    }
}
