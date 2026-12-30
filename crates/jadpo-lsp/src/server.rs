//! The server's state and what it does with each message. It keeps one
//! database for its whole life (docs/compiler-runtime.md §2.4): an edit
//! sets one file's text and the next check recomputes only what that
//! changes. Diagnostics are the same as `jadpo check`'s, from the same
//! queries ([`crate::checking`]), published once a burst of edits has been
//! read ([`crate::serve`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use jadpo_check::graph::{Found, graph, lookup};
use jadpo_db::Loaded;
use lsp_server::{ErrorCode, Message, Notification, Request, Response};
use lsp_types::notification::{
    DidChangeTextDocument, DidChangeWatchedFiles, DidCloseTextDocument, DidOpenTextDocument,
    Initialized, Notification as _,
};
use lsp_types::request::{
    CodeActionRequest, CodeActionResolveRequest, Completion, DocumentLinkRequest,
    DocumentSymbolRequest, FoldingRangeRequest, Formatting, GotoDefinition, HoverRequest,
    PrepareRenameRequest, References, RegisterCapability, Rename, Request as _,
};
use lsp_types::{
    DidChangeTextDocumentParams, DidChangeWatchedFilesParams,
    DidChangeWatchedFilesRegistrationOptions, DidCloseTextDocumentParams,
    DidOpenTextDocumentParams, FileChangeType, FileSystemWatcher, GlobPattern,
    GotoDefinitionParams, GotoDefinitionResponse, Hover, HoverContents, HoverParams,
    HoverProviderCapability, InitializeParams, InitializeResult, Location, MarkupContent,
    MarkupKind, OneOf, PositionEncodingKind, Registration, RegistrationParams, ServerCapabilities,
    ServerInfo, TextDocumentSyncCapability, TextDocumentSyncKind, TextDocumentSyncOptions, Uri,
};

use crate::checking::Check;
use crate::convert::{self, Encoding};
use crate::hover;

/// A language server over one project.
#[derive(Debug)]
pub struct Server {
    loaded: Option<Loaded>,
    encoding: Encoding,
    /// What each file was last published with.
    pub(crate) published: BTreeMap<String, Vec<lsp_types::Diagnostic>>,
    /// Files the editor has open, whose text the editor owns.
    open: BTreeSet<String>,
    /// Whether the project needs a check: something changed since the last
    /// one was started, or that one was stopped.
    pub(crate) dirty: bool,
    /// How many edits the project has had, which a check started now
    /// carries.
    pub(crate) version: u64,
    /// What the last check found, until the next edit.
    pub(crate) problems: Option<Arc<Vec<jadpo_diag::Diagnostic>>>,
    /// Whether the editor watches files for the server when asked.
    can_watch: bool,
    /// The project root as the editor names it, which may reach it
    /// through a symbolic link; every URI sent back is under it, so it
    /// attaches to the editor's documents.
    shown_root: Option<PathBuf>,
    /// Whether the editor asks for a code action's edit only once it is
    /// chosen (`codeAction/resolve`); otherwise the edit comes with it.
    pub(crate) resolves_edits: bool,
    /// Whether the editor fills in a completion's snippet placeholders;
    /// otherwise a call is completed as its name.
    pub(crate) snippets: bool,
    /// The plan a query's hover reads its SQL from, built once the project
    /// has no errors and kept until the next edit.
    pub(crate) plan: Option<Arc<jadpo_plan::Plan>>,
    /// Whether the editor asks whether a name can be renamed before it
    /// asks for the new name (`textDocument/prepareRename`).
    prepares_renames: bool,
}

impl Server {
    /// The server for an editor's `initialize` request, and its answer.
    /// The project is the one holding the workspace's first folder, found
    /// by walking up to `app.jadpo`, or that folder's files on their own.
    pub fn initialize(params: &InitializeParams, cwd: &Path) -> (Server, InitializeResult) {
        #[allow(deprecated)]
        let folder = params
            .workspace_folders
            .as_ref()
            .and_then(|folders| folders.first())
            .and_then(|folder| convert::path_of(&folder.uri))
            .or_else(|| params.root_uri.as_ref().and_then(convert::path_of))
            .or_else(|| params.root_path.as_ref().map(PathBuf::from))
            .unwrap_or_else(|| cwd.to_path_buf());
        #[allow(deprecated)]
        let given = params
            .workspace_folders
            .as_ref()
            .and_then(|folders| folders.first())
            .map(|folder| &folder.uri)
            .or(params.root_uri.as_ref())
            .and_then(convert::given_path_of);
        let folder = folder.canonicalize().unwrap_or(folder);
        let offered = params
            .capabilities
            .general
            .as_ref()
            .and_then(|general| general.position_encodings.as_ref());
        let encoding = if offered.is_some_and(|kinds| kinds.contains(&PositionEncodingKind::UTF8)) {
            Encoding::Utf8
        } else {
            Encoding::Utf16
        };
        let loaded = folder.is_dir().then(|| jadpo_db::load(&folder));
        let shown_root = match (&loaded, given) {
            (Some(loaded), Some(given)) => shown_root(&loaded.root, &folder, &given),
            _ => None,
        };
        let mut server = Server::new(loaded, encoding);
        server.shown_root = shown_root;
        // The first flush publishes what the project already has wrong.
        server.dirty = true;
        server.resolves_edits = params
            .capabilities
            .text_document
            .as_ref()
            .and_then(|text| text.code_action.as_ref())
            .and_then(|action| action.resolve_support.as_ref())
            .is_some_and(|support| support.properties.iter().any(|p| p == "edit"));
        server.snippets = params
            .capabilities
            .text_document
            .as_ref()
            .and_then(|text| text.completion.as_ref())
            .and_then(|completion| completion.completion_item.as_ref())
            .and_then(|item| item.snippet_support)
            .unwrap_or(false);
        server.prepares_renames = params
            .capabilities
            .text_document
            .as_ref()
            .and_then(|text| text.rename.as_ref())
            .and_then(|rename| rename.prepare_support)
            .unwrap_or(false);
        server.can_watch = params
            .capabilities
            .workspace
            .as_ref()
            .and_then(|workspace| workspace.did_change_watched_files.as_ref())
            .and_then(|watched| watched.dynamic_registration)
            .unwrap_or(false);
        let result = capabilities(encoding, server.prepares_renames);
        (server, result)
    }

    /// A server over an already loaded project.
    pub fn new(loaded: Option<Loaded>, encoding: Encoding) -> Server {
        Server {
            loaded,
            encoding,
            published: BTreeMap::new(),
            open: BTreeSet::new(),
            dirty: false,
            version: 0,
            problems: None,
            can_watch: false,
            shown_root: None,
            resolves_edits: false,
            snippets: false,
            plan: None,
            prepares_renames: false,
        }
    }

    /// The root every URI sent to the editor is under.
    pub(crate) fn uri_root<'a>(&'a self, loaded: &'a Loaded) -> &'a Path {
        self.shown_root.as_deref().unwrap_or(&loaded.root)
    }

    /// What to send once the editor has said it is ready: a request to
    /// watch the project's `.jadpo` files, so changes made outside the
    /// editor (a `git checkout`, another tool) are checked too.
    pub fn started(&self) -> Vec<Message> {
        if !self.can_watch {
            return Vec::new();
        }
        let watchers = DidChangeWatchedFilesRegistrationOptions {
            watchers: ["**/*.jadpo", "**/*.jadpo_record", "**/jadpo.lock"]
                .into_iter()
                .map(|glob| FileSystemWatcher {
                    glob_pattern: GlobPattern::String(glob.to_string()),
                    kind: None,
                })
                .collect(),
        };
        let registration = Registration {
            id: "jadpo-files".to_string(),
            method: DidChangeWatchedFiles::METHOD.to_string(),
            register_options: serde_json::to_value(watchers).ok(),
        };
        vec![Message::Request(Request::new(
            lsp_server::RequestId::from("jadpo-watch".to_string()),
            RegisterCapability::METHOD.to_string(),
            RegistrationParams {
                registrations: vec![registration],
            },
        ))]
    }

    pub fn loaded(&self) -> Option<&Loaded> {
        self.loaded.as_ref()
    }

    pub(crate) fn loaded_mut(&mut self) -> Option<&mut Loaded> {
        self.loaded.as_mut()
    }

    pub(crate) fn encoding(&self) -> Encoding {
        self.encoding
    }

    /// Handles one message from the editor; what to send back.
    pub fn handle(&mut self, message: Message) -> Vec<Message> {
        match message {
            Message::Request(request) => vec![Message::Response(self.request(request))],
            Message::Notification(notification) => {
                self.notification(notification);
                Vec::new()
            }
            Message::Response(_) => Vec::new(),
        }
    }

    fn request(&mut self, request: Request) -> Response {
        let id = request.id.clone();
        match request.method.as_str() {
            HoverRequest::METHOD => match serde_json::from_value::<HoverParams>(request.params) {
                Ok(params) => Response::new_ok(id, self.hover(&params)),
                Err(error) => invalid(id, &error),
            },
            GotoDefinition::METHOD => {
                match serde_json::from_value::<GotoDefinitionParams>(request.params) {
                    Ok(params) => Response::new_ok(id, self.definition(&params)),
                    Err(error) => invalid(id, &error),
                }
            }
            Completion::METHOD => {
                match serde_json::from_value::<lsp_types::CompletionParams>(request.params) {
                    Ok(params) => Response::new_ok(id, self.completion(&params)),
                    Err(error) => invalid(id, &error),
                }
            }
            References::METHOD => {
                match serde_json::from_value::<lsp_types::ReferenceParams>(request.params) {
                    Ok(params) => Response::new_ok(id, self.references(&params)),
                    Err(error) => invalid(id, &error),
                }
            }
            Formatting::METHOD => {
                match serde_json::from_value::<lsp_types::DocumentFormattingParams>(request.params)
                {
                    Ok(params) => Response::new_ok(id, self.formatting(&params)),
                    Err(error) => invalid(id, &error),
                }
            }
            CodeActionRequest::METHOD => {
                match serde_json::from_value::<lsp_types::CodeActionParams>(request.params) {
                    Ok(params) => Response::new_ok(id, self.code_actions(&params)),
                    Err(error) => invalid(id, &error),
                }
            }
            CodeActionResolveRequest::METHOD => {
                match serde_json::from_value::<lsp_types::CodeAction>(request.params) {
                    Ok(action) => Response::new_ok(id, self.resolve(action)),
                    Err(error) => invalid(id, &error),
                }
            }
            PrepareRenameRequest::METHOD => {
                match serde_json::from_value::<lsp_types::TextDocumentPositionParams>(
                    request.params,
                ) {
                    Ok(params) => answered(
                        id,
                        self.prepare_rename(&params)
                            .map(|answer| serde_json::to_value(answer).unwrap_or_default()),
                    ),
                    Err(error) => invalid(id, &error),
                }
            }
            Rename::METHOD => {
                match serde_json::from_value::<lsp_types::RenameParams>(request.params) {
                    Ok(params) => answered(
                        id,
                        self.rename(&params)
                            .map(|answer| serde_json::to_value(answer).unwrap_or_default()),
                    ),
                    Err(error) => invalid(id, &error),
                }
            }
            DocumentSymbolRequest::METHOD => {
                match serde_json::from_value::<lsp_types::DocumentSymbolParams>(request.params) {
                    Ok(params) => Response::new_ok(id, self.record_symbols(&params.text_document)),
                    Err(error) => invalid(id, &error),
                }
            }
            FoldingRangeRequest::METHOD => {
                match serde_json::from_value::<lsp_types::FoldingRangeParams>(request.params) {
                    Ok(params) => Response::new_ok(id, self.record_folds(&params.text_document)),
                    Err(error) => invalid(id, &error),
                }
            }
            DocumentLinkRequest::METHOD => {
                match serde_json::from_value::<lsp_types::DocumentLinkParams>(request.params) {
                    Ok(params) => Response::new_ok(id, self.record_links(&params.text_document)),
                    Err(error) => invalid(id, &error),
                }
            }
            method => Response::new_err(
                id,
                ErrorCode::MethodNotFound as i32,
                format!("jadpo lsp doesn't answer `{method}` yet"),
            ),
        }
    }

    fn notification(&mut self, notification: Notification) {
        let params = notification.params;
        match notification.method.as_str() {
            Initialized::METHOD => self.dirty = true,
            DidOpenTextDocument::METHOD => {
                if let Ok(params) = serde_json::from_value::<DidOpenTextDocumentParams>(params)
                    && let Some(path) = self.relative(&params.text_document.uri)
                {
                    self.open.insert(path.clone());
                    self.edit(|loaded| put(loaded, &path, params.text_document.text));
                }
            }
            DidChangeTextDocument::METHOD => {
                if let Ok(params) = serde_json::from_value::<DidChangeTextDocumentParams>(params)
                    && let Some(path) = self.relative(&params.text_document.uri)
                    && let Some(change) = params.content_changes.into_iter().last()
                {
                    // The server asks for whole texts, so the last change is
                    // the document.
                    self.edit(|loaded| put(loaded, &path, change.text));
                }
            }
            DidCloseTextDocument::METHOD => {
                if let Ok(params) = serde_json::from_value::<DidCloseTextDocumentParams>(params)
                    && let Some(path) = self.relative(&params.text_document.uri)
                {
                    // Unsaved changes go with the editor: the disk is the
                    // text now.
                    self.open.remove(&path);
                    self.edit(|loaded| reload(loaded, &path));
                }
            }
            DidChangeWatchedFiles::METHOD => {
                if let Ok(params) = serde_json::from_value::<DidChangeWatchedFilesParams>(params) {
                    for change in params.changes {
                        let Some(path) = self.relative(&change.uri) else {
                            continue;
                        };
                        if self.open.contains(&path) {
                            continue;
                        }
                        if change.typ == FileChangeType::DELETED {
                            self.edit(|loaded| {
                                loaded.remove(&path);
                                loaded.set_record(&path, None);
                            });
                        } else {
                            self.edit(|loaded| reload(loaded, &path));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn edit(&mut self, change: impl FnOnce(&mut Loaded)) {
        if let Some(loaded) = self.loaded.as_mut() {
            change(loaded);
            self.dirty = true;
            self.version += 1;
            self.problems = None;
            self.plan = None;
        }
    }

    /// The project-relative path of a document inside the project.
    pub(crate) fn relative(&self, uri: &Uri) -> Option<String> {
        let loaded = self.loaded.as_ref()?;
        loaded.relative(&convert::path_of(uri)?)
    }

    /// Checks the project here, when anything was edited, and publishes
    /// every file's diagnostics that changed since the last time. The
    /// server's loop checks on another thread instead.
    pub fn flush(&mut self) -> Vec<Message> {
        match self.next_check().and_then(Check::run) {
            Some(checked) => self.publish(checked),
            None => Vec::new(),
        }
    }

    /// Whether `request` needs every error in the project, and the check
    /// that finds them hasn't ended: a code action, a query's hover, which
    /// shows its SQL once there are none, or a typed hole's.
    pub(crate) fn waits(&self, request: &Request) -> bool {
        if self.problems.is_some() || self.loaded.is_none() {
            return false;
        }
        match request.method.as_str() {
            CodeActionRequest::METHOD | CodeActionResolveRequest::METHOD => true,
            HoverRequest::METHOD => serde_json::from_value::<HoverParams>(request.params.clone())
                .is_ok_and(|params| {
                    let at = &params.text_document_position_params;
                    self.may_be_hole(&at.text_document.uri, at.position)
                        || self
                            .found(&at.text_document.uri, at.position)
                            .is_some_and(|(found, _, _)| is_query(&found))
                }),
            _ => false,
        }
    }

    /// Whether a `_` that isn't part of a name touches `position`, as a
    /// typed hole's does.
    fn may_be_hole(&self, uri: &Uri, position: lsp_types::Position) -> bool {
        let Some((path, offset)) = self.place(uri, position) else {
            return false;
        };
        let Some(file) = self.loaded.as_ref().and_then(|loaded| {
            let file = loaded.file(&path)?;
            Some(file.text(&loaded.db).as_bytes())
        }) else {
            return false;
        };
        let named = |at: Option<usize>| {
            at.and_then(|at| file.get(at))
                .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        };
        let hole = |at: usize| {
            file.get(at) == Some(&b'_') && !named(at.checked_sub(1)) && !named(Some(at + 1))
        };
        let offset = offset as usize;
        hole(offset) || offset.checked_sub(1).is_some_and(hole)
    }

    /// The node or local under the cursor, with the file's text and the
    /// name's range.
    fn found(
        &self,
        uri: &Uri,
        position: lsp_types::Position,
    ) -> Option<(Found, String, (u32, u32))> {
        let loaded = self.loaded.as_ref()?;
        let path = self.relative(uri)?;
        let file = loaded.file(&path)?;
        let text = file.text(&loaded.db).clone();
        let offset = convert::offset(&text, position, self.encoding)?;
        let (found, range) = lookup(&loaded.db, loaded.project, file, offset)?;
        Some((found, text, range))
    }

    fn hover(&mut self, params: &HoverParams) -> Option<Hover> {
        let position = &params.text_document_position_params;
        if let Some(hole) = self.hole_hover(&position.text_document.uri, position.position) {
            return Some(hole);
        }
        let (found, text, (start, end)) =
            self.found(&position.text_document.uri, position.position)?;
        let sql = match &found {
            Found::Node(key) if is_query(&found) => Some(self.query_sql(key)),
            _ => None,
        };
        let loaded = self.loaded.as_ref()?;
        let graph = graph(&loaded.db, loaded.project);
        let mut value = hover::render(graph, &found)?;
        if let Some(sql) = sql {
            value.push_str("\n\n");
            value.push_str(&sql);
        }
        Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value,
            }),
            range: Some(convert::range(&text, start, end, self.encoding)),
        })
    }

    /// Hovering over a typed hole shows what its error says (area 2,
    /// "Typed holes"): the type that goes there and what in scope fits.
    fn hole_hover(&self, uri: &Uri, position: lsp_types::Position) -> Option<Hover> {
        if !self.may_be_hole(uri, position) {
            return None;
        }
        let loaded = self.loaded.as_ref()?;
        let path = self.relative(uri)?;
        let file = loaded.file(&path)?;
        let text = file.text(&loaded.db).clone();
        let offset = convert::offset(&text, position, self.encoding)?;
        let problems = self.problems();
        let (problem, span) = problems.iter().find_map(|problem| {
            let label = problem.primary.as_ref()?;
            (problem.hole.is_some()
                && label.span.path == path
                && label.span.start <= offset
                && offset <= label.span.end)
                .then(|| (problem, label.span.clone()))
        })?;
        Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value: hover::hole(problem)?,
            }),
            range: Some(convert::range(&text, span.start, span.end, self.encoding)),
        })
    }

    /// A translation call goes to its message and its wording (area 10).
    fn translation_definition(
        &self,
        uri: &Uri,
        position: lsp_types::Position,
    ) -> Option<GotoDefinitionResponse> {
        let loaded = self.loaded.as_ref()?;
        let file = loaded.file(&self.relative(uri)?)?;
        let text = file.text(&loaded.db).clone();
        let offset = convert::offset(&text, position, self.encoding)?;
        let targets = jadpo_check::translations::definitions::definitions(
            &loaded.db,
            loaded.project,
            file,
            offset,
        )?;
        let mut places = Vec::new();
        for target in targets {
            let file = loaded.file(&target.path)?;
            let text = file.text(&loaded.db);
            places.push(Location {
                uri: convert::uri_of(&self.uri_root(loaded).join(&target.path))?,
                range: convert::range(text, target.start, target.end, self.encoding),
            });
        }
        Some(GotoDefinitionResponse::Array(places))
    }

    fn definition(&self, params: &GotoDefinitionParams) -> Option<GotoDefinitionResponse> {
        let position = &params.text_document_position_params;
        if let Some(found) =
            self.translation_definition(&position.text_document.uri, position.position)
        {
            return Some(found);
        }
        let (Found::Node(key), _, _) =
            self.found(&position.text_document.uri, position.position)?
        else {
            return None;
        };
        let loaded = self.loaded.as_ref()?;
        let graph = graph(&loaded.db, loaded.project);
        let place = graph.get(&key)?.place.clone()?;
        let file = loaded.file(&place.file)?;
        let text = file.text(&loaded.db);
        Some(GotoDefinitionResponse::Scalar(Location {
            uri: convert::uri_of(&self.uri_root(loaded).join(&place.file))?,
            range: convert::range(text, place.start, place.end, self.encoding),
        }))
    }
}

impl Server {
    /// Every place the name under the cursor is used, from the checker's
    /// own resolution of each (`jadpo_check::graph::references`), its
    /// declaration too when the editor asks.
    fn references(&self, params: &lsp_types::ReferenceParams) -> Option<Vec<Location>> {
        let position = &params.text_document_position;
        let loaded = self.loaded.as_ref()?;
        let file = loaded.file(&self.relative(&position.text_document.uri)?)?;
        let text = file.text(&loaded.db).clone();
        let offset = convert::offset(&text, position.position, self.encoding)?;
        let found = jadpo_check::graph::references(&loaded.db, loaded.project, file, offset)?;
        let mut out = Vec::new();
        for reference in found {
            if reference.declaration && !params.context.include_declaration {
                continue;
            }
            let Some(file) = loaded.file(&reference.path) else {
                continue;
            };
            let Some(uri) = convert::uri_of(&self.uri_root(loaded).join(&reference.path)) else {
                continue;
            };
            out.push(Location {
                uri,
                range: convert::range(
                    file.text(&loaded.db),
                    reference.start,
                    reference.end,
                    self.encoding,
                ),
            });
        }
        Some(out)
    }

    /// The document as `jadpo fmt` writes it, as one edit of the whole
    /// text; none when it is formatted already or doesn't parse, whose
    /// errors the diagnostics show.
    fn formatting(
        &mut self,
        params: &lsp_types::DocumentFormattingParams,
    ) -> Option<Vec<lsp_types::TextEdit>> {
        let path = self.relative(&params.text_document.uri)?;
        let encoding = self.encoding;
        let loaded = self.loaded.as_mut()?;
        let text = loaded.file(&path)?.text(&loaded.db).clone();
        let Ok(formatted) = jadpo_check::formatting::formatted(loaded, &path) else {
            return Some(Vec::new());
        };
        if formatted == text {
            return Some(Vec::new());
        }
        Some(vec![lsp_types::TextEdit {
            range: convert::range(&text, 0, text.len() as u32, encoding),
            new_text: formatted,
        }])
    }
}

/// Whether `found` is a query, whose hover shows its SQL.
fn is_query(found: &Found) -> bool {
    matches!(found, Found::Node(key) if key.kind() == Some(jadpo_graph::Kind::Query))
}

/// Whether `path` is a generated record: a `.jadpo_record` file or
/// `jadpo.lock`.
pub(crate) fn is_record(path: &str) -> bool {
    jadpo_db::record::kind_of(path).is_some() || jadpo_db::record::renamed(path).is_some()
}

/// Sets the text the editor holds for `path`: a source file's, or a
/// record's.
fn put(loaded: &mut Loaded, path: &str, text: String) {
    if jadpo_db::role(path, loaded.project.layout(&loaded.db)) == Some(jadpo_db::Role::Record) {
        loaded.set_record(path, Some(text));
    } else {
        loaded.set_text(path, text);
    }
}

/// Reads `path` from disk again, a source file or a record.
fn reload(loaded: &mut Loaded, path: &str) {
    if jadpo_db::role(path, loaded.project.layout(&loaded.db)) == Some(jadpo_db::Role::Record) {
        let text = std::fs::read(loaded.on_disk(path))
            .ok()
            .and_then(|bytes| jadpo_db::held_text(path, bytes).ok());
        loaded.set_record(path, text);
    } else {
        loaded.reload(path);
    }
}

impl Server {
    /// The text of the record a document is, when it is one.
    fn record_text(
        &self,
        document: &lsp_types::TextDocumentIdentifier,
    ) -> Option<(String, String)> {
        let path = self.relative(&document.uri)?;
        if !is_record(&path) {
            return None;
        }
        let text = self.loaded.as_ref()?.record(&path)?;
        Some((path, jadpo_db::record::normalise(&text).into_owned()))
    }

    fn record_symbols(
        &self,
        document: &lsp_types::TextDocumentIdentifier,
    ) -> Option<lsp_types::DocumentSymbolResponse> {
        let (_, text) = self.record_text(document)?;
        Some(lsp_types::DocumentSymbolResponse::Nested(
            crate::records::symbols(&text, self.encoding),
        ))
    }

    fn record_folds(
        &self,
        document: &lsp_types::TextDocumentIdentifier,
    ) -> Option<Vec<lsp_types::FoldingRange>> {
        let (_, text) = self.record_text(document)?;
        Some(crate::records::folds(&text))
    }

    /// A link on each file a fact names that is there.
    fn record_links(
        &self,
        document: &lsp_types::TextDocumentIdentifier,
    ) -> Option<Vec<lsp_types::DocumentLink>> {
        let (path, text) = self.record_text(document)?;
        let loaded = self.loaded.as_ref()?;
        let mut out = Vec::new();
        for (start, end, file) in crate::records::files(&text) {
            let Some(target) = crate::records::joined(&path, file) else {
                continue;
            };
            if !loaded.on_disk(&target).is_file() {
                continue;
            }
            let Some(uri) = convert::uri_of(&self.uri_root(loaded).join(&target)) else {
                continue;
            };
            out.push(lsp_types::DocumentLink {
                range: convert::range(&text, start, end, self.encoding),
                target: Some(uri),
                tooltip: None,
                data: None,
            });
        }
        Some(out)
    }
}

/// The project root `root` (a real path) as the editor names it, given
/// that it named the real folder `real` as `given`: the same number of
/// folders up from what it gave.
fn shown_root(root: &Path, real: &Path, given: &Path) -> Option<PathBuf> {
    if given == real {
        return None;
    }
    let up = real.strip_prefix(root).ok()?.components().count();
    let mut shown = given.to_path_buf();
    for _ in 0..up {
        shown = shown.parent()?.to_path_buf();
    }
    Some(shown)
}

fn invalid(id: lsp_server::RequestId, error: &serde_json::Error) -> Response {
    Response::new_err(
        id,
        ErrorCode::InvalidParams as i32,
        format!("the request's parameters aren't valid: {error}"),
    )
}

/// A request's result, or the reason it was refused, which the editor
/// shows.
fn answered(id: lsp_server::RequestId, result: Result<serde_json::Value, String>) -> Response {
    match result {
        Ok(result) => Response::new_ok(id, result),
        Err(reason) => Response::new_err(id, ErrorCode::RequestFailed as i32, reason),
    }
}

/// What the server can do, told to the editor once; `prepares_renames`
/// when the editor asks whether a name can be renamed first.
fn capabilities(encoding: Encoding, prepares_renames: bool) -> InitializeResult {
    InitializeResult {
        capabilities: ServerCapabilities {
            position_encoding: Some(match encoding {
                Encoding::Utf8 => PositionEncodingKind::UTF8,
                Encoding::Utf16 => PositionEncodingKind::UTF16,
            }),
            text_document_sync: Some(TextDocumentSyncCapability::Options(
                TextDocumentSyncOptions {
                    open_close: Some(true),
                    change: Some(TextDocumentSyncKind::FULL),
                    ..TextDocumentSyncOptions::default()
                },
            )),
            hover_provider: Some(HoverProviderCapability::Simple(true)),
            completion_provider: Some(lsp_types::CompletionOptions {
                trigger_characters: Some(
                    crate::completion::TRIGGERS
                        .iter()
                        .map(|trigger| trigger.to_string())
                        .collect(),
                ),
                resolve_provider: Some(false),
                ..lsp_types::CompletionOptions::default()
            }),
            definition_provider: Some(OneOf::Left(true)),
            document_symbol_provider: Some(OneOf::Left(true)),
            folding_range_provider: Some(lsp_types::FoldingRangeProviderCapability::Simple(true)),
            document_link_provider: Some(lsp_types::DocumentLinkOptions {
                resolve_provider: Some(false),
                work_done_progress_options: Default::default(),
            }),
            references_provider: Some(OneOf::Left(true)),
            document_formatting_provider: Some(OneOf::Left(true)),
            rename_provider: Some(if prepares_renames {
                OneOf::Right(lsp_types::RenameOptions {
                    prepare_provider: Some(true),
                    work_done_progress_options: Default::default(),
                })
            } else {
                OneOf::Left(true)
            }),
            code_action_provider: Some(lsp_types::CodeActionProviderCapability::Options(
                lsp_types::CodeActionOptions {
                    code_action_kinds: Some(vec![
                        lsp_types::CodeActionKind::REFACTOR_REWRITE,
                        lsp_types::CodeActionKind::QUICKFIX,
                    ]),
                    resolve_provider: Some(true),
                    work_done_progress_options: Default::default(),
                },
            )),
            ..ServerCapabilities::default()
        },
        server_info: Some(ServerInfo {
            name: "jadpo".to_string(),
            version: Some(env!("CARGO_PKG_VERSION").to_string()),
        }),
    }
}
