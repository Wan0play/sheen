//! The file manager. It asks for things (`Ask`) and is told about them (`Msg`); it never touches a file itself.
use crate::canvas::{Align, Picture, Text};
use crate::films::{self, is_film, is_sound, Film, Screen, Skim};
use crate::flow::{between, Flow};
use crate::text::{self as words, bytes, ext_of, items, join, name_of, natural, parent_of, when};
use crate::ui::{ease, g, id, nth, Cmd, Cursor, Hit, Input, Item, Key, Memory, Menu, Out, Part, Picked, Poke, Scroll, Ui};
pub use crate::LockInfo as LockerInfo;
use crate::{pack, preview, raw, signs, space, tags};
use crate::{rect, Canvas, Color, Palette, Rect};
use serde::{Deserialize, Serialize};
use sheen_core::edit::TextBox;
use sheen_core::i18n::{tr, tr_ctx};
use sheen_core::rename::{has_collisions, preview_batch_with_existing, CaseTransform, RenamePreview, RenameSpec};
use sheen_core::tasks::is_pc;
use sheen_core::trf;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub dir: bool,
    pub size: u64,
    /// Seconds since 1970, local time.
    pub modified: i64,
    pub created: i64,
    pub hidden: bool,
    /// What Windows calls this kind of file.
    pub kind: String,
    /// Where it was before it was deleted.
    pub from: String,
    /// Only the name is here; the content would have to be fetched first.
    pub online: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Place {
    Home,
    Pc,
    Bin,
    Folder(String),
    /// Virtual browsing & management inside an archive (`inner` is `""` at archive root or `"a/b"`).
    /// `.zip` supports atomic in-place edits; foreign archives (`.7z`/`.rar`/`.tar`/`.gz`/`.xz`/`.zst`/`.bz2`/`.iso`) are read-only.
    Archive {
        archive: String,
        inner: String,
    },
    /// Smart Collection or Color Tag filtered view.
    Smart(tags::SmartQuery),
}
impl std::hash::Hash for Place {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Place::Home | Place::Pc | Place::Bin => {}
            Place::Folder(p) => p.hash(state),
            Place::Archive { archive, inner } => {
                archive.hash(state);
                inner.hash(state);
            }
            Place::Smart(q) => match q {
                tags::SmartQuery::LargeFiles(n) => {
                    0u8.hash(state);
                    n.hash(state);
                }
                tags::SmartQuery::ModifiedWithinSecs(s) => {
                    1u8.hash(state);
                    s.hash(state);
                }
                tags::SmartQuery::Archives => 2u8.hash(state),
                tags::SmartQuery::Images => 3u8.hash(state),
                tags::SmartQuery::Tagged(id) => {
                    4u8.hash(state);
                    id.hash(state);
                }
            },
        }
    }
}
impl Place {
    pub fn archive(archive: impl Into<String>, inner: impl Into<String>) -> Place {
        Place::Archive { archive: raw::display_path(&archive.into()), inner: pack::norm_inner(&inner.into()) }
    }
    pub fn path(&self) -> Option<&str> {
        match self {
            Place::Folder(p) => Some(p),
            _ => None,
        }
    }
    pub fn is_archive(&self) -> bool {
        matches!(self, Place::Archive { .. })
    }
    pub fn is_writable_archive(&self) -> bool {
        matches!(self, Place::Archive { archive, .. } if pack::is_writable_archive(archive))
    }
    pub fn is_smart(&self) -> bool {
        matches!(self, Place::Smart(_))
    }
    pub fn archive_parts(&self) -> Option<(&str, &str)> {
        match self {
            Place::Archive { archive, inner } => Some((archive, inner)),
            _ => None,
        }
    }
    /// Path shown in the address bar, tooltips, and split-pane headers.
    pub fn display_path(&self) -> Option<String> {
        match self {
            Place::Folder(p) => Some(p.clone()),
            Place::Archive { archive, inner } => {
                if inner.is_empty() {
                    Some(archive.clone())
                } else {
                    Some(format!("{archive}\\{}", inner.replace('/', "\\")))
                }
            }
            _ => None,
        }
    }
    /// Real folder to watch on disk for external changes.
    fn watch_dir(&self) -> Option<String> {
        match self {
            Place::Folder(p) => Some(p.clone()),
            Place::Archive { archive, .. } => parent_of(archive),
            _ => None,
        }
    }
    /// Target encoded for drag-drop / paste (real folder path, or writable `archive.zip::inner`).
    fn drop_target(&self) -> Option<String> {
        match self {
            Place::Folder(p) => Some(p.clone()),
            Place::Archive { archive, inner } if pack::is_writable_archive(archive) => Some(pack::archive_target(archive, inner)),
            _ => None,
        }
    }
    pub fn name(&self) -> String {
        match self {
            Place::Home => tr_ctx("Home|files", "Home").into(),
            Place::Pc => tr("This PC").into(),
            Place::Bin => tr("Recycle Bin").into(),
            Place::Folder(p) => name_of(p).into(),
            Place::Archive { archive, inner } => {
                if inner.is_empty() {
                    name_of(archive).into()
                } else {
                    inner.rsplit('/').next().unwrap_or(inner).into()
                }
            }
            Place::Smart(q) => smart_label(q, None),
        }
    }
    fn glyph(&self) -> char {
        match self {
            Place::Home => g::HOME,
            Place::Pc => g::PC,
            Place::Bin => g::DELETE,
            Place::Folder(_) => g::FOLDER,
            Place::Archive { .. } => g::ZIP,
            Place::Smart(q) => match q {
                tags::SmartQuery::LargeFiles(_) => g::SPEED,
                tags::SmartQuery::ModifiedWithinSecs(_) => g::CLOCK,
                tags::SmartQuery::Archives => g::ZIP,
                tags::SmartQuery::Images => g::PICTURES,
                tags::SmartQuery::Tagged(_) => g::PIN,
            },
        }
    }
}
/// A folder everybody has, or one that was pinned.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub name: String,
    pub path: String,
    pub glyph: char,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Drive {
    pub name: String,
    pub path: String,
    pub free: u64,
    pub total: u64,
    pub removable: bool,
    /// A telephone or camera, which only Windows' own window can show.
    pub foreign: bool,
    /// There is a disk, but nothing on it that Windows can read.
    pub blank: bool,
    /// Which disk this is, as the next one can get the same letter. Empty where nothing can be formatted: in the network, and
    /// where a program only makes up a disk.
    pub volume: String,
    /// What its maker calls it.
    pub device: String,
    /// Why it cannot be formatted after all.
    pub needed: Option<Needed>,
}
/// What would be gone with a disk that is in use for good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Needed {
    Windows,
    /// The folder of whoever is signed in.
    User,
    /// This program runs from it.
    Us,
}
/// Who uses a disk just now.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Users {
    /// Windows keeps its page file there, so it cannot let go of it.
    pub pages: bool,
    /// Programs with something open there, or running from it.
    pub programs: Vec<String>,
}
/// What a picture shows and how large it should be.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Pic {
    /// A path, or `*.ext` for all files of a kind.
    pub of: String,
    pub px: u32,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Copy {
        from: Vec<String>,
        into: String,
    },
    Move {
        from: Vec<String>,
        into: String,
    },
    Rename {
        path: String,
        name: String,
    },
    /// Batch rename pairs of `(old_full_path, new_filename)`.
    RenameBatch {
        pairs: Vec<(String, String)>,
    },
    Delete {
        paths: Vec<String>,
        forever: bool,
    },
    NewFolder {
        into: String,
    },
    NewFile {
        into: String,
        name: String,
    },
    Zip {
        paths: Vec<String>,
        into: String,
    },
    Unzip {
        path: String,
        into: String,
    },
    /// Extract selected entries/folders from `archive` into `into` (or all if `entries` is empty).
    ZipExtract {
        archive: String,
        entries: Vec<String>,
        into: String,
    },
    /// Atomically add files/folders from disk into `inner` inside `archive`.
    ZipAdd {
        archive: String,
        inner: String,
        paths: Vec<String>,
    },
    /// Atomically remove entries/subtrees from `archive`.
    ZipDelete {
        archive: String,
        entries: Vec<String>,
    },
    /// Atomically rename an entry or folder subtree inside `archive`.
    ZipRename {
        archive: String,
        entry: String,
        name: String,
    },
    /// Atomically create a new folder inside `archive`.
    ZipNewFolder {
        archive: String,
        inner: String,
    },
    /// Each thing to a place and a name of its own: undoing, and coming back from the bin.
    Back {
        pairs: Vec<(String, String)>,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OpId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictChoice {
    Skip,
    Replace,
    KeepBoth,
    Cancel,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WishKind {
    #[default]
    Open,
    Save,
    Folder,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    List {
        tab: u64,
        gen: u64,
        place: Place,
    },
    Search {
        tab: u64,
        gen: u64,
        root: String,
        query: String,
    },
    Picture(Pic),
    /// Pictures that were asked for and are not there yet are no longer wanted.
    Forget,
    /// Places, drives, recent files.
    Sides,
    Watch(Option<String>),
    Op(OpId, Op),
    CancelOp(OpId),
    ResolveConflict {
        id: OpId,
        choice: ConflictChoice,
        apply_all: bool,
    },
    Open(Vec<String>),
    /// Copy or cut files to the clipboard, paste them from there.
    Clip {
        paths: Vec<String>,
        cut: bool,
    },
    Paste {
        into: String,
    },
    Say(String),
    Properties(Vec<String>),
    Terminal {
        dir: String,
        admin: bool,
    },
    /// Another window like this one.
    Window(Place),
    /// Something this window cannot show.
    Foreign(String),
    /// The menu of Windows, with everything other programs added.
    More {
        paths: Vec<String>,
        dir: String,
        at: (f32, f32),
    },
    Drag(Vec<String>),
    EmptyBin,
    Glance(String),
    Diff(String, String),
    PdfPage {
        path: String,
        page: u32,
    },
    GitInfo(String),
    FindDuplicates(String),
    Checksums(String),
    FolderSizes(String),
    Lockers(String),
    OpenTasksLock(String),
    EndLocker(u32),
    Save(String),
    Tabs(String),
    /// How long a film or a sound is, and how large.
    Film(String),
    /// Pictures from all over a film, beginning with this one. Whichever was asked for before is no longer wanted.
    Frames {
        path: String,
        first: usize,
    },
    /// Bring a file here that is stored online.
    Fetch(String),
    ClearClip,
    /// Who uses this disk.
    Users(String),
    /// The window of Windows where the page file is set up.
    PageFile,
    /// Open the format window of Windows for the disk with this path, if it is still the same one.
    Format {
        path: String,
        volume: String,
    },
    /// For the program that asked for files. The window closes then.
    Answer(Answer),
}
/// What another program wants when it asks for files.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wish {
    /// More than one will do.
    pub many: bool,
    /// The kinds it offers, such as `Pictures (*.png;*.jpg)`, and the one that is on.
    pub kinds: Vec<String>,
    pub kind: usize,
    pub mode: WishKind,
    /// Suggested file name pre-filled by the calling app in `WishKind::Save` dialogs.
    pub name: String,
}
impl Wish {
    /// How the names of the kind that is on may end. `None` if anything goes, or if Windows does not tell.
    fn ends(&self) -> Option<Vec<String>> {
        let k = self.kinds.get(self.kind)?;
        let end = k.rfind(')')?;
        let start = k[..end].rfind('(')? + 1;
        let list = &k[start..end];
        let v: Vec<&str> = list.split([';', ',']).map(str::trim).filter(|p| !p.is_empty()).collect();
        // Anything but a plain ending is more than we understand.
        (!v.is_empty() && v.iter().all(|p| p.starts_with("*.") && p.len() > 2 && !p[1..].contains(['*', '?']))).then(|| v.iter().map(|p| p[1..].to_lowercase()).collect())
    }
    /// What a kind is called, without the endings.
    fn label(k: &str) -> &str {
        let s = k.find("(*").map_or(k, |i| k[..i].trim());
        if s.is_empty() {
            k
        } else {
            s
        }
    }
}
/// What came of it.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Files(Vec<String>),
    /// The dialog of Windows, after all.
    Windows,
}
/// The first part of a file, if it is text.
pub type Glance = Option<String>;
#[derive(Clone, Debug)]
pub enum Msg {
    Listed {
        tab: u64,
        gen: u64,
        result: Result<Vec<Entry>, String>,
    },
    Found {
        tab: u64,
        gen: u64,
        found: Vec<Entry>,
        done: bool,
    },
    Picture(Pic, Option<Arc<Picture>>),
    Sides {
        spots: Vec<Spot>,
        drives: Vec<Drive>,
        recent: Vec<Entry>,
        user: String,
    },
    /// Something in a folder is different.
    Changed(String),
    Progress {
        id: OpId,
        done: u64,
        total: u64,
        current: String,
    },
    Conflict {
        id: OpId,
        path: String,
        is_dir: bool,
    },
    Done {
        id: OpId,
        made: Vec<String>,
        undo: Option<Op>,
        error: Option<String>,
    },
    Glance(String, Glance),
    Diff(Vec<preview::DiffLine>),
    PdfPage {
        path: String,
        page: u32,
        total: u32,
        picture: Option<Arc<Picture>>,
    },
    GitInfo(String, Option<tags::GitFolderInfo>),
    Duplicates {
        dir: String,
        groups: Vec<space::DupGroup>,
        /// Files that were left out because they are stored online.
        online: u64,
    },
    Film(String, Option<Film>),
    Frame {
        path: String,
        n: usize,
        picture: Arc<Picture>,
    },
    /// A file that was stored online is on this PC now, or could not be fetched.
    Fetched(String, Result<(), String>),
    Checksums {
        path: String,
        sha256: String,
        sha512: String,
    },
    FolderSizes {
        path: String,
        sizes: Vec<(String, u64)>,
    },
    Lockers(String, Vec<LockerInfo>),
    Users(String, Users),
    /// What the clipboard holds: whether files, and which of them were cut.
    Clip {
        files: bool,
        cut: Vec<String>,
    },
    /// Now it is known what the program wants.
    Wish(Wish),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum By {
    #[default]
    Name,
    Date,
    Kind,
    Size,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Look {
    #[default]
    Details,
    Tiles,
    Icons,
}
/// How one folder is shown.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct View {
    pub look: Look,
    pub icon: f32,
    pub by: By,
    pub down: bool,
}
impl Default for View {
    fn default() -> Self {
        View { look: Look::Details, icon: 96.0, by: By::Name, down: false }
    }
}
/// What is remembered from one window to the next.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub view: View,
    /// Folders that look different from the rest.
    pub views: BTreeMap<String, View>,
    pub pins: Vec<String>,
    pub hidden: bool,
    pub pane: bool,
    pub split: bool,
    /// Widths of the columns after the name.
    pub columns: [f32; 3],
    pub side: f32,
    /// Where files for another program were found last.
    pub asked: String,
    /// Persistent file color tags.
    #[serde(default)]
    pub tags: tags::TagStore,
    /// Files opens with the tabs it was closed with.
    pub reopen: bool,
    /// Films and sounds in a preview play without sound.
    pub muted: bool,
    /// Icons of ours for files, in place of those of each app.
    pub own_icons: bool,
}
/// The tabs of a window, kept in a file of their own: `Kept` is written by every window, and they would take turns.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tabs {
    pub places: Vec<Place>,
    pub on: usize,
}
/// Whether the tabs of this window are the ones to come back to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Session {
    /// There is another window already, or this one chooses files for a program.
    #[default]
    No,
    /// Opened for one folder, by a link or a program. That alone must not push aside what was open before.
    Several,
    Yes,
}
const MAX_TABS: usize = 40;
const MAX_CLOSED: usize = 20;
impl Default for Kept {
    fn default() -> Self {
        Kept {
            view: View::default(),
            views: BTreeMap::new(),
            pins: vec![],
            hidden: false,
            pane: false,
            split: false,
            columns: [150.0, 150.0, 92.0],
            side: 212.0,
            asked: String::new(),
            tags: tags::TagStore::default(),
            reopen: true,
            muted: false,
            own_icons: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Do {
    Open,
    OpenTab,
    OpenWindow,
    Cut,
    Copy,
    Paste,
    Rename,
    Delete,
    Forever,
    Restore,
    EmptyBin,
    NewFolder,
    NewFile(&'static str),
    Zip,
    Unzip,
    ArchiveExtractAll,
    ArchiveExtractSelected,
    ArchiveOpenFolder,
    CopyPath,
    Pin(String),
    Unpin(String),
    Properties,
    Terminal(bool),
    More,
    By(By),
    Turn,
    Look(Look, f32),
    Hidden,
    OwnIcons,
    Undo,
    Redo,
    All,
    Refresh,
    Show,
    ToggleSplit,
    CopyToOther,
    MoveToOther,
    Checksums(String),
    FolderSizes(String),
    FindDuplicates,
    TagMenu((f32, f32)),
    ToggleTag(String),
    ClearTags,
    Lockers(String),
    /// Show another of the kinds a program offers.
    Of(usize),
    Go(Place),
    TabOf(Place),
    CloseTab(usize),
    Reopen,
    KeepTabs,
    CloseOthers(usize),
    /// Ask before the disk with this path is formatted.
    Format(String),
    PropertiesOf(String),
    MoreOf(String),
}

struct Tab {
    id: u64,
    place: Place,
    back: Vec<(Place, f32)>,
    forward: Vec<Place>,
    gen: u64,
    all: Vec<Entry>,
    /// What is shown, as places in `all`.
    shown: Vec<usize>,
    chosen: HashSet<String>,
    /// Where a range starts, and where the keyboard is; places in `shown`.
    anchor: usize,
    at: Option<usize>,
    scroll: Scroll,
    view: View,
    loading: bool,
    searching: bool,
    error: Option<String>,
    query: String,
    /// When what is shown came, and from which side.
    came: f64,
    side: f32,
    /// To be chosen once it is there.
    want: Vec<String>,
    rename: bool,
    /// Friendly notice when an archive reports encrypted entries.
    encrypted_note: Option<String>,
    /// Where things were drawn, so that they can glide when the order changes.
    flow: Flow<Entry>,
}
impl Tab {
    fn entry(&self, n: usize) -> Option<&Entry> {
        self.all.get(*self.shown.get(n)?)
    }
    fn chosen(&self) -> Vec<&Entry> {
        self.shown.iter().filter_map(|i| self.all.get(*i)).filter(|e| self.chosen.contains(&e.path)).collect()
    }
    fn paths(&self) -> Vec<String> {
        self.chosen().into_iter().map(|e| e.path.clone()).collect()
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Held {
    No,
    /// On a thing that was chosen or not before; it may become a drag.
    Thing {
        n: usize,
        from: (f32, f32),
        was: bool,
    },
    /// Around things, from a place in the list.
    Around {
        x: f32,
        y: f32,
    },
    Column {
        n: usize,
        from: f32,
        was: f32,
    },
    Side {
        from: f32,
        was: f32,
    },
    Tab {
        n: usize,
        from: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OpMode {
    Normal { cut_paste: bool },
    Undo,
    Redo,
}

#[derive(Clone, Debug)]
struct ActiveOp {
    id: OpId,
    label: &'static str,
    started: f64,
    done: u64,
    total: u64,
    current: String,
}

#[derive(Clone, Debug)]
struct ConflictPrompt {
    id: OpId,
    path: String,
    is_dir: bool,
    apply_all: bool,
    born: f64,
}

#[derive(Clone, Debug)]
struct BatchRenameModal {
    paths: Vec<String>,
    names: Vec<String>,
    other_existing: Vec<String>,
    spec: RenameSpec,
    born: f64,
    scroll: Scroll,
}

#[derive(Clone, Debug)]
struct FormatModal {
    drive: Drive,
    /// Not known yet while this is `None`.
    users: Option<Users>,
    born: f64,
}

#[derive(Clone, Debug)]
struct LockerModal {
    path: String,
    lockers: Vec<LockerInfo>,
    born: f64,
    scroll: Scroll,
}

#[derive(Clone, Debug)]
enum GlanceTarget {
    Single(String),
    Diff { left: String, right: String, lines: Option<Vec<preview::DiffLine>> },
}

#[derive(Clone, Debug)]
struct PdfGlance {
    path: String,
    page: u32,
    total: u32,
    picture: Option<Arc<Picture>>,
    loading: bool,
}

#[derive(Clone, Debug)]
struct DupModal {
    dir: String,
    scanning: bool,
    groups: Vec<space::DupGroup>,
    online: u64,
    checked: HashSet<String>,
    born: f64,
    scroll: Scroll,
}

pub struct Files {
    tabs: Vec<Tab>,
    on: usize,
    right: Option<Tab>,
    active_pane: u8,
    ids: u64,
    pub kept: Kept,
    /// Files that are on their way from where they are stored.
    fetching: HashSet<String>,
    session: Session,
    /// The tabs as they were written down last.
    told: Tabs,
    /// Closed tabs with the place they had, the last one at the end.
    closed: Vec<(usize, Tab)>,
    spots: Vec<Spot>,
    drives: Vec<Drive>,
    recent: Vec<Entry>,
    user: String,
    pics: HashMap<Pic, (Option<Arc<Picture>>, bool)>,
    /// What is known about films and sounds, `None` until it is, or if nothing is to be known.
    films: HashMap<String, Option<Film>>,
    skims: Vec<Skim>,
    /// The film the pointer rests on, and since when.
    on_film: Option<(String, f64)>,
    /// The film in the preview goes on, and is to go somewhere.
    film_on: bool,
    film_seek: Option<f64>,
    pic_use: VecDeque<Pic>,
    mem: Memory,
    menu: Option<(Menu<Do>, String)>,
    held: Held,
    rename: Option<(String, bool)>,
    batch_rename: Option<BatchRenameModal>,
    locker_modal: Option<LockerModal>,
    format_modal: Option<FormatModal>,
    dup_modal: Option<DupModal>,
    /// A name that was clicked alone waits to be renamed.
    slow: Option<(String, f64)>,
    glance: Option<(GlanceTarget, f64)>,
    /// The icon it grew out of.
    glance_from: Option<Rect>,
    /// The one that is just closing, and since when.
    unglanced: Option<(String, f64)>,
    glance_scroll: Scroll,
    glance_code: Option<(String, Vec<Vec<preview::Span>>)>,
    glance_csv: Option<(String, Vec<Vec<String>>)>,
    pdf_glance: Option<PdfGlance>,
    texts: HashMap<String, Option<String>>,
    text_use: VecDeque<String>,
    checksums: HashMap<String, (String, String)>,
    checksum_use: VecDeque<String>,
    checksum_pending: HashSet<String>,
    folder_sizes: HashMap<String, Vec<(String, u64)>>,
    folder_size_use: VecDeque<String>,
    size_scanning: Option<String>,
    show_sizes: Option<String>,
    sizes_treemap: bool,
    sizes_scroll: Scroll,
    git_info: HashMap<String, Option<tags::GitFolderInfo>>,
    git_info_use: VecDeque<String>,
    smart_open: bool,
    tags_open: bool,
    undo: Vec<Op>,
    redo: Vec<Op>,
    next_op_id: u64,
    op_modes: HashMap<OpId, OpMode>,
    op_paths: HashMap<OpId, Vec<String>>,
    active_ops: Vec<ActiveOp>,
    conflict: Option<ConflictPrompt>,
    cut_paste: bool,
    say: Option<(String, f64, bool)>,
    /// When the last of these was read out.
    heard_at: f64,
    typed: (String, f64),
    can_paste: bool,
    cut: HashSet<String>,
    editing: bool,
    side_scroll: Scroll,
    /// Something to bring into view, once the sizes are known.
    bring: Option<usize>,
    /// Letters typed into the search wait for the next ones.
    ask_at: Option<f64>,
    over: Option<String>,
    around: Option<Rect>,
    base: HashSet<String>,
    now: i64,
    scale: f32,
    asks: Vec<Ask>,
    /// This window chooses files for another program.
    wish: Option<Wish>,
    /// Current Save As filename mirrored across `frame()` while `self.mem` is taken into `ui.m`.
    save_name: String,
}

const ROW: f32 = 34.0;
const SEARCH: &str = "search";
const PATH: &str = "path";
const NAME: &str = "rename";
const SAVE_NAME: &str = "save_name";
const COMPARE_HASH: &str = "compare_hash";
const BR_FIND: &str = "br_find";
const BR_REPLACE: &str = "br_replace";
const BR_PREFIX: &str = "br_prefix";
const BR_SUFFIX: &str = "br_suffix";
const BR_PATTERN: &str = "br_pattern";
const MAX_PICS: usize = 512;
const MAX_FILMS: usize = 4000;
const MAX_TEXTS: usize = 64;
const MAX_CHECKSUMS: usize = 32;
const MAX_FOLDER_SIZES: usize = 16;
const MAX_GIT_INFO: usize = 32;
/// Files whose picture says more than the icon of their kind.
const SEEN: &[&str] = &[
    "png", "jpg", "jpeg", "jfif", "gif", "bmp", "webp", "avif", "heic", "heif", "tif", "tiff", "ico", "svg", "psd", "raw", "arw", "cr2", "cr3", "nef", "dng", "mp4", "mov", "mkv", "avi", "webm",
    "wmv", "m4v", "mts", "mxf", "pdf", "exe", "lnk", "url", "msi", "scr", "blend", "docx", "pptx", "xlsx",
];
const PICTURES: &[&str] = &[
    "png", "jpg", "jpeg", "jfif", "gif", "bmp", "webp", "avif", "heic", "heif", "tif", "tiff", "ico", "psd", "raw", "arw", "cr2", "cr3", "nef", "dng", "mp4", "mov", "mkv", "avi", "webm", "wmv",
    "m4v", "mts", "mxf", "pdf", "svg",
];
const TEXTS: &[&str] = &[
    "txt",
    "md",
    "log",
    "ini",
    "cfg",
    "conf",
    "toml",
    "yaml",
    "yml",
    "json",
    "xml",
    "csv",
    "rs",
    "py",
    "js",
    "ts",
    "tsx",
    "jsx",
    "html",
    "css",
    "c",
    "h",
    "cpp",
    "hpp",
    "cs",
    "java",
    "go",
    "rb",
    "php",
    "sh",
    "bat",
    "cmd",
    "ps1",
    "srt",
    "vtt",
    "lua",
    "sql",
    "gitignore",
    "env",
    "usda",
    "cube",
];

impl Files {
    /// `keep` is what `Ask::Save` handed out last time.
    pub fn new(keep: &str, place: Place, choose: Option<String>) -> Files {
        Self::new_inner(keep, place, choose, None)
    }
    /// A window that chooses files for another program.
    pub fn asking(keep: &str, place: Place) -> Files {
        Self::asking_wish(keep, place, Wish::default())
    }
    /// A window that chooses files/folders/save-targets with an upfront `Wish`.
    pub fn asking_wish(keep: &str, place: Place, wish: Wish) -> Files {
        Self::new_inner(keep, place, None, Some(wish))
    }
    fn new_inner(keep: &str, place: Place, choose: Option<String>, wish: Option<Wish>) -> Files {
        let mut place = match place {
            Place::Folder(p) => Place::Folder(norm_folder(&p)),
            Place::Archive { archive, inner } => Place::archive(archive, inner),
            other => other,
        };
        if wish.is_some() {
            if let Place::Archive { archive, .. } = place {
                place = parent_of(&archive).map(Place::Folder).unwrap_or(Place::Home);
            }
        }
        let initial_save_name = wish.as_ref().filter(|w| w.mode == WishKind::Save).map(|w| w.name.trim().to_string()).unwrap_or_default();
        let mut f = Files {
            tabs: vec![],
            on: 0,
            right: None,
            active_pane: 0,
            ids: 0,
            kept: serde_json::from_str(keep).unwrap_or_default(),
            spots: vec![],
            drives: vec![],
            recent: vec![],
            user: String::new(),
            pics: HashMap::new(),
            pic_use: VecDeque::new(),
            mem: Memory::default(),
            menu: None,
            held: Held::No,
            rename: None,
            batch_rename: None,
            locker_modal: None,
            format_modal: None,
            dup_modal: None,
            slow: None,
            glance: None,
            glance_from: None,
            films: HashMap::new(),
            skims: vec![],
            on_film: None,
            film_on: true,
            film_seek: None,
            unglanced: None,
            glance_scroll: Scroll::default(),
            glance_code: None,
            glance_csv: None,
            pdf_glance: None,
            texts: HashMap::new(),
            text_use: VecDeque::new(),
            checksums: HashMap::new(),
            checksum_use: VecDeque::new(),
            checksum_pending: HashSet::new(),
            folder_sizes: HashMap::new(),
            folder_size_use: VecDeque::new(),
            size_scanning: None,
            show_sizes: None,
            sizes_treemap: true,
            sizes_scroll: Scroll::default(),
            git_info: HashMap::new(),
            git_info_use: VecDeque::new(),
            smart_open: true,
            tags_open: true,
            undo: vec![],
            redo: vec![],
            next_op_id: 1,
            op_modes: HashMap::new(),
            op_paths: HashMap::new(),
            active_ops: vec![],
            conflict: None,
            cut_paste: false,
            say: None,
            heard_at: 0.0,
            typed: (String::new(), 0.0),
            can_paste: false,
            cut: HashSet::new(),
            editing: false,
            side_scroll: Scroll::default(),
            bring: None,
            ask_at: None,
            over: None,
            around: None,
            base: HashSet::new(),
            now: 0,
            scale: 1.0,
            asks: vec![Ask::Sides],
            fetching: HashSet::new(),
            session: Session::No,
            told: Tabs::default(),
            closed: vec![],
            wish,
            save_name: initial_save_name,
        };
        if let Some(w) = f.wish.as_ref().filter(|w| w.mode == WishKind::Save) {
            let entry = f.mem.boxes.entry(id(SAVE_NAME)).or_default();
            if !w.name.is_empty() {
                *entry = TextBox::new(&f.save_name);
            }
        }
        f.add_tab(place.clone(), 0.0);
        f.tabs[0].want.extend(choose.map(|c| raw::display_path(&c)));
        if f.wish.is_none() && f.kept.split {
            f.open_right_pane(place);
        }
        f
    }
    fn one(&self) -> bool {
        self.wish.as_ref().is_some_and(|w| w.mode != WishKind::Open || !w.many)
    }
    fn emit_op(&mut self, op: Op, mode: OpMode, label: &'static str, now: f64) -> OpId {
        let op_id = OpId(self.next_op_id);
        self.next_op_id += 1;
        let paths = match &op {
            Op::Delete { paths, .. } => paths.clone(),
            Op::Move { from, .. } => from.clone(),
            Op::Rename { path, .. } | Op::Unzip { path, .. } => vec![path.clone()],
            Op::ZipAdd { archive, .. } | Op::ZipDelete { archive, .. } | Op::ZipRename { archive, .. } | Op::ZipNewFolder { archive, .. } | Op::ZipExtract { archive, .. } => {
                vec![archive.clone()]
            }
            Op::RenameBatch { pairs } => pairs.iter().map(|(p, _)| p.clone()).collect(),
            _ => vec![],
        };
        if !paths.is_empty() {
            self.op_paths.insert(op_id, paths);
        }
        self.op_modes.insert(op_id, mode);
        self.active_ops.push(ActiveOp { id: op_id, label, started: now, done: 0, total: 0, current: String::new() });
        self.asks.push(Ask::Op(op_id, op));
        op_id
    }
    /// The files or folder that would be handed over now.
    fn answer(&self) -> Vec<String> {
        let save_name = self.mem.boxes.get(&id(SAVE_NAME)).map_or(self.save_name.as_str(), |b| b.text.as_str());
        self.answer_with(save_name)
    }
    fn answer_with(&self, save_name: &str) -> Vec<String> {
        if self.t().place == Place::Bin || self.t().place.is_archive() {
            return vec![];
        }
        let Some(w) = &self.wish else {
            return vec![];
        };
        match w.mode {
            WishKind::Open => {
                let v = self.t().chosen().into_iter().filter(|e| !e.dir).map(|e| e.path.clone());
                v.take(if self.one() { 1 } else { usize::MAX }).collect()
            }
            WishKind::Folder => {
                if let Some(dir) = self.t().chosen().into_iter().find(|e| e.dir).map(|e| e.path.clone()) {
                    vec![dir]
                } else if let Place::Folder(p) = &self.t().place {
                    vec![p.clone()]
                } else {
                    vec![]
                }
            }
            WishKind::Save => {
                let Place::Folder(dir) = &self.t().place else { return vec![] };
                let raw_name = save_name.trim();
                if raw_name.is_empty() || words::bad_name(raw_name).is_some() {
                    return vec![];
                }
                let mut name = raw_name.to_string();
                if !name.contains('.') {
                    if let Some(ext) = w.ends().and_then(|v| v.into_iter().next()) {
                        name.push_str(&ext);
                    }
                }
                vec![join(dir, &name)]
            }
        }
    }
    fn hand_over(&mut self, files: Vec<String>, cmds: &mut Vec<Cmd>) {
        if let Some(up) = files.first().and_then(|f| parent_of(f)) {
            self.kept.asked = up;
            self.save();
        }
        self.asks.push(Ask::Answer(Answer::Files(files)));
        cmds.push(Cmd::Close);
    }
    pub fn title(&self) -> String {
        if let Some(w) = &self.wish {
            return match w.mode {
                WishKind::Save => tr("Save file"),
                WishKind::Folder => tr("Choose a folder"),
                WishKind::Open => {
                    if w.many {
                        tr("Choose files")
                    } else {
                        tr("Choose a file")
                    }
                }
            }
            .into();
        }
        if self.active_pane == 1 {
            if let Some(r) = &self.right {
                return r.place.name();
            }
        }
        self.tabs.get(self.on).map_or(tr("Files").into(), |t| t.place.name())
    }
    pub fn asks(&mut self) -> Vec<Ask> {
        self.tell_tabs();
        std::mem::take(&mut self.asks)
    }
    pub fn typing(&self) -> bool {
        self.mem.focus.is_some()
    }
    fn tab(&mut self) -> &mut Tab {
        if self.active_pane == 1 {
            if let Some(r) = self.right.as_mut() {
                return r;
            }
        }
        &mut self.tabs[self.on]
    }
    fn t(&self) -> &Tab {
        if self.active_pane == 1 {
            if let Some(r) = &self.right {
                return r;
            }
        }
        &self.tabs[self.on]
    }
    fn other_tab(&self) -> Option<&Tab> {
        let r = self.right.as_ref()?;
        Some(if self.active_pane == 0 { r } else { &self.tabs[self.on] })
    }
    fn other_tab_mut(&mut self) -> Option<&mut Tab> {
        let r = self.right.as_mut()?;
        Some(if self.active_pane == 0 { r } else { &mut self.tabs[self.on] })
    }
    fn other_dir(&self) -> Option<String> {
        self.other_tab()?.place.path().map(str::to_string)
    }
    fn other_writable_archive(&self) -> Option<(String, String)> {
        self.other_tab()?.place.archive_parts().filter(|(a, _)| pack::is_writable_archive(a)).map(|(a, i)| (a.to_string(), i.to_string()))
    }
    fn place_name(&self, p: &Place) -> String {
        match p {
            Place::Smart(q) => smart_label(q, Some(&self.kept.tags)),
            _ => p.name(),
        }
    }
    fn make_tab(&mut self, place: Place, now: f64) -> Tab {
        self.ids += 1;
        let view = self.view_of(&place);
        Tab {
            id: self.ids,
            place,
            back: vec![],
            forward: vec![],
            gen: 0,
            all: vec![],
            shown: vec![],
            chosen: HashSet::new(),
            anchor: 0,
            at: None,
            scroll: Scroll::default(),
            view,
            loading: true,
            searching: false,
            error: None,
            query: String::new(),
            came: now,
            side: 0.0,
            want: vec![],
            rename: false,
            encrypted_note: None,
            flow: Flow::default(),
        }
    }
    fn open_right_pane(&mut self, place: Place) {
        let mut t = self.make_tab(place.clone(), 0.0);
        t.gen += 1;
        let (tab, gen) = (t.id, t.gen);
        match &place {
            Place::Home | Place::Pc => {
                t.loading = false;
            }
            Place::Folder(dir) => {
                let d = dir.clone();
                self.asks.push(Ask::List { tab, gen, place });
                if self.wish.is_none() {
                    self.asks.push(Ask::GitInfo(d));
                }
            }
            _ => self.asks.push(Ask::List { tab, gen, place }),
        }
        self.right = Some(t);
    }
    pub fn toggle_split(&mut self, _now: f64) {
        if self.wish.is_some() {
            return;
        }
        if self.right.is_some() {
            self.right = None;
            self.active_pane = 0;
            self.kept.split = false;
            self.arrive_again();
        } else {
            let place = self.t().place.clone();
            self.open_right_pane(place);
            self.kept.split = true;
            self.active_pane = 0;
        }
        self.save();
    }
    fn switch_pane(&mut self, to: u8) {
        if self.right.is_none() || self.active_pane == to {
            return;
        }
        self.active_pane = to;
        self.arrive_again();
    }
    fn view_of(&self, p: &Place) -> View {
        match p {
            Place::Bin => View { by: By::Date, down: true, look: Look::Details, ..self.kept.view },
            Place::Folder(p) => self.kept.views.get(&p.to_lowercase()).copied().unwrap_or(self.kept.view),
            Place::Archive { .. } | Place::Smart(_) => View { look: Look::Details, ..self.kept.view },
            _ => self.kept.view,
        }
    }
    fn add_tab(&mut self, place: Place, now: f64) {
        let mut place = match place {
            Place::Folder(p) => Place::Folder(norm_folder(&p)),
            Place::Archive { archive, inner } => Place::archive(archive, inner),
            other => other,
        };
        if self.wish.is_some() {
            if let Place::Archive { archive, .. } = place {
                place = parent_of(&archive).map(Place::Folder).unwrap_or(Place::Home);
            }
        }
        self.active_pane = 0;
        let t = self.make_tab(place, now);
        let at = if self.tabs.is_empty() { 0 } else { self.on + 1 };
        self.tabs.insert(at, t);
        self.on = at;
        self.arrive();
    }
    /// Closed, but not forgotten yet.
    fn put_by(&mut self, n: usize, mut t: Tab) {
        (t.all, t.shown) = (vec![], vec![]);
        t.chosen.clear();
        self.closed.push((n, t));
        if self.closed.len() > MAX_CLOSED {
            self.closed.remove(0);
        }
    }
    /// The tab that was closed last comes back to where it was, with the way that led to it.
    fn reopen_tab(&mut self, now: f64) {
        let Some((n, was)) = self.closed.pop() else { return };
        self.active_pane = 0;
        let mut t = self.make_tab(was.place, now);
        (t.back, t.forward) = (was.back, was.forward);
        let n = n.min(self.tabs.len());
        self.tabs.insert(n, t);
        self.on = n;
        self.arrive();
    }
    /// The tabs of last time, instead of the one this window was made with. Only the one in front is read; the others are when
    /// somebody looks at them.
    pub fn resume(mut self, text: &str, session: Session, now: f64) -> Files {
        self.session = session;
        let Ok(Tabs { mut places, on }) = serde_json::from_str::<Tabs>(text) else { return self };
        places.truncate(MAX_TABS);
        if session != Session::Yes || !self.kept.reopen || self.wish.is_some() || places.is_empty() {
            return self;
        }
        self.tabs.clear();
        for p in places {
            let t = self.make_tab(p, now);
            self.tabs.push(t);
        }
        self.on = on.min(self.tabs.len() - 1);
        self.arrive();
        self
    }
    fn tell_tabs(&mut self) {
        let mine = match self.session {
            Session::Yes => true,
            Session::Several => self.tabs.len() > 1 || !self.told.places.is_empty(),
            Session::No => false,
        };
        if !mine || self.on == self.told.on && self.tabs.iter().map(|t| &t.place).eq(&self.told.places) {
            return;
        }
        self.told = Tabs { places: self.tabs.iter().map(|t| t.place.clone()).collect(), on: self.on };
        self.asks.push(Ask::Tabs(serde_json::to_string(&self.told).unwrap_or_default()));
    }
    fn close_tab(&mut self, n: usize, ui_cmds: &mut Vec<Cmd>) {
        if self.tabs.len() == 1 {
            ui_cmds.push(Cmd::Close);
            return;
        }
        let t = self.tabs.remove(n);
        self.put_by(n, t);
        if self.on > n || self.on >= self.tabs.len() {
            self.on -= 1;
        }
        self.active_pane = 0;
        self.arrive_again();
    }
    /// The tab that is on shows a new place.
    fn arrive(&mut self) {
        self.leave_fields();
        let (tab, gen, place) = {
            let t = self.tab();
            t.gen += 1;
            (t.loading, t.searching, t.error, t.encrypted_note) = (true, false, None, None);
            t.query.clear();
            (t.id, t.gen, t.place.clone())
        };
        self.mem.boxes.insert(id(SEARCH), TextBox::default());
        self.pics.retain(|_, p| p.1);
        self.films.retain(|_, f| f.is_some());
        if self.films.len() > MAX_FILMS {
            self.films.clear();
        }
        self.asks.push(Ask::Forget);
        self.asks.push(Ask::Watch(place.watch_dir()));
        match &place {
            Place::Home | Place::Pc => {
                self.tab().loading = false;
                self.asks.push(Ask::Sides);
            }
            Place::Folder(dir) => {
                let d = dir.clone();
                self.asks.push(Ask::List { tab, gen, place });
                if self.wish.is_none() {
                    self.asks.push(Ask::GitInfo(d));
                }
            }
            _ => self.asks.push(Ask::List { tab, gen, place }),
        }
    }
    /// Another tab is on, which may have missed something.
    fn arrive_again(&mut self) {
        self.leave_fields();
        if std::mem::take(&mut self.tab().rename) && !self.t().chosen.is_empty() {
            self.start_rename_inner(true);
        }
        let q = self.t().query.clone();
        self.mem.boxes.insert(id(SEARCH), TextBox::new(&q));
        self.asks.push(Ask::Watch(self.t().place.watch_dir()));
        if q.is_empty() {
            self.refresh();
        }
    }
    fn leave_fields(&mut self) {
        self.mem.focus = None;
        (self.editing, self.rename, self.slow, self.glance, self.pdf_glance, self.ask_at) = (false, None, None, None, None, None);
        self.unglanced = None;
        self.held = Held::No;
    }
    pub fn refresh(&mut self) {
        let (tab, gen, place, empty_q) = {
            let t = self.tab();
            if !t.query.is_empty() {
                (t.id, t.gen, t.place.clone(), false)
            } else {
                t.gen += 1;
                (t.id, t.gen, t.place.clone(), true)
            }
        };
        if !empty_q {
            return self.search();
        }
        match &place {
            Place::Home | Place::Pc => self.asks.push(Ask::Sides),
            Place::Folder(dir) => {
                let d = dir.clone();
                self.asks.push(Ask::List { tab, gen, place });
                if self.wish.is_none() {
                    self.asks.push(Ask::GitInfo(d));
                }
            }
            _ => self.asks.push(Ask::List { tab, gen, place }),
        }
    }
    fn refresh_inactive(&mut self) {
        let (tab, gen, place) = if self.active_pane == 0 {
            let Some(r) = self.right.as_mut() else { return };
            if !r.query.is_empty() {
                return;
            }
            r.gen += 1;
            (r.id, r.gen, r.place.clone())
        } else {
            let t = &mut self.tabs[self.on];
            if !t.query.is_empty() {
                return;
            }
            t.gen += 1;
            (t.id, t.gen, t.place.clone())
        };
        if let Place::Folder(ref dir) = place {
            let d = dir.clone();
            self.asks.push(Ask::List { tab, gen, place });
            if self.wish.is_none() {
                self.asks.push(Ask::GitInfo(d));
            }
        } else if matches!(place, Place::Bin | Place::Archive { .. } | Place::Smart(_)) {
            self.asks.push(Ask::List { tab, gen, place });
        }
    }
    pub fn go(&mut self, to: Place, now: f64) {
        let mut redirect_want = None;
        let to = match to {
            Place::Folder(p) => Place::Folder(norm_folder(&p)),
            Place::Archive { archive, inner: _ } if self.wish.is_some() => {
                let arch = raw::display_path(&archive);
                redirect_want = Some(arch.clone());
                parent_of(&arch).map(Place::Folder).unwrap_or(Place::Home)
            }
            Place::Archive { archive, inner } => Place::archive(archive, inner),
            other => other,
        };
        if self.t().place == to {
            if let Some(w) = redirect_want {
                self.tab().want = vec![w];
            }
            return self.refresh();
        }
        let view = self.view_of(&to);
        let t = self.tab();
        // Coming up from a folder or archive, select the child we came from.
        let from = redirect_want.or_else(|| match (&t.place, &to) {
            (Place::Folder(p), Place::Folder(dst)) if parent_of(p).as_deref() == Some(dst.as_str()) => Some(p.clone()),
            (Place::Archive { archive, inner }, Place::Folder(dst)) if inner.is_empty() && parent_of(archive).as_deref() == Some(dst.as_str()) => Some(archive.clone()),
            (Place::Archive { archive, inner }, Place::Archive { archive: dst_a, inner: dst_i })
                if archive.eq_ignore_ascii_case(dst_a) && pack::inner_parent(inner).as_deref() == Some(dst_i.as_str()) =>
            {
                Some(pack::entry_path(archive, inner))
            }
            _ => None,
        });
        let was = std::mem::replace(&mut t.place, to);
        t.back.push((was, t.scroll.at));
        t.forward.clear();
        t.want = from.into_iter().collect();
        self.moved(view, now, 1.0);
    }
    fn moved(&mut self, view: View, now: f64, side: f32) {
        let t = self.tab();
        t.view = view;
        t.all.clear();
        t.shown.clear();
        t.chosen.clear();
        (t.at, t.anchor, t.came, t.side) = (None, 0, now, side);
        t.scroll = Scroll::default();
        t.flow.clear();
        self.arrive();
    }
    fn back(&mut self, now: f64) {
        if let Some((p, y)) = self.tab().back.pop() {
            let t = self.tab();
            let was = std::mem::replace(&mut t.place, p.clone());
            t.want = was.path().map(str::to_string).into_iter().collect();
            t.forward.push(was);
            let view = self.view_of(&p);
            self.moved(view, now, -1.0);
            self.tab().scroll.jump(y);
        }
    }
    fn forward(&mut self, now: f64) {
        if let Some(p) = self.tab().forward.pop() {
            let t = self.tab();
            let y = t.scroll.at;
            let was = std::mem::replace(&mut t.place, p.clone());
            t.back.push((was, y));
            let view = self.view_of(&p);
            self.moved(view, now, 1.0);
        }
    }
    fn up(&mut self, now: f64) {
        let to = match &self.t().place {
            Place::Folder(p) => parent_of(p).map_or(Place::Pc, Place::Folder),
            Place::Archive { archive, inner } => match pack::inner_parent(inner) {
                Some(parent_inner) => Place::archive(archive.clone(), parent_inner),
                None => parent_of(archive).map_or(Place::Pc, Place::Folder),
            },
            Place::Pc | Place::Bin | Place::Smart(_) => Place::Home,
            Place::Home => return,
        };
        self.go(to, now);
        self.tab().side = -1.0;
    }
    fn search(&mut self) {
        let root = match &self.t().place {
            Place::Folder(p) => p.clone(),
            Place::Archive { archive, inner } => pack::archive_target(archive, inner),
            // Everywhere: the host knows what that is.
            Place::Home | Place::Pc => String::new(),
            Place::Bin | Place::Smart(_) => return self.arrange(),
        };
        let t = self.tab();
        t.gen += 1;
        t.searching = true;
        t.all.clear();
        t.shown.clear();
        t.scroll.jump(0.0);
        let ask = Ask::Search { tab: t.id, gen: t.gen, root, query: t.query.clone() };
        self.asks.push(ask);
    }

    /// Sort and filter what the tab that is on has.
    fn arrange(&mut self) {
        let hidden = self.kept.hidden;
        let ends = self.wish.as_ref().and_then(Wish::ends);
        let now = self.now;
        let tags = self.kept.tags.clone();
        let t = self.tab();
        Self::arrange_tab(t, hidden, ends.as_deref(), now, &tags);
    }
    fn arrange_tab(t: &mut Tab, hidden: bool, ends: Option<&[String]>, now_local: i64, tags: &tags::TagStore) {
        let bin = t.place == Place::Bin;
        let smart = match &t.place {
            Place::Smart(q) => Some(q.clone()),
            _ => None,
        };
        let fits = |e: &Entry| e.dir || ends.is_none_or(|v| v.iter().any(|x| e.name.to_lowercase().ends_with(x)));
        let at = t.at.and_then(|n| t.entry(n)).map(|e| e.path.clone());
        let q = if bin || smart.is_some() { t.query.to_lowercase() } else { String::new() };
        let mut v: Vec<usize> = (0..t.all.len())
            .filter(|i| {
                let e = &t.all[*i];
                (hidden || !e.hidden) && fits(e) && (q.is_empty() || e.name.to_lowercase().contains(&q)) && smart.as_ref().is_none_or(|sq| tags::matches_smart(e, now_local, sq, tags))
            })
            .collect();
        let (all, view) = (&t.all, t.view);
        v.sort_by(|a, b| {
            let (a, b) = (&all[*a], &all[*b]);
            let o = match view.by {
                By::Name => natural(&a.name, &b.name),
                By::Date => a.modified.cmp(&b.modified),
                By::Kind => a.kind.cmp(&b.kind),
                By::Size => a.size.cmp(&b.size),
            };
            let o = if view.down { o.reverse() } else { o };
            b.dir.cmp(&a.dir).then(o).then_with(|| natural(&a.name, &b.name))
        });
        t.shown = v;
        let there: HashSet<&String> = t.shown.iter().map(|i| &t.all[*i].path).collect();
        t.chosen.retain(|p| there.contains(p));
        // The results of a search come in by and by, which would never come to rest.
        if t.query.is_empty() {
            t.flow.due(|p| there.contains(&p.to_string()));
        } else {
            t.flow.clear();
        }
        t.at = at.and_then(|p| (0..t.shown.len()).find(|n| t.all[t.shown[*n]].path == p));
    }
    fn set_view(&mut self, change: impl FnOnce(&mut View)) {
        let was = self.t().view;
        change(&mut self.tab().view);
        if (was.look, was.icon) != (self.t().view.look, self.t().view.icon) {
            self.tab().flow.clear();
        }
        let v = self.t().view;
        match self.t().place.path().map(str::to_lowercase) {
            Some(p) => {
                self.kept.views.insert(p, v);
                // The oldest do not matter; the map only must not grow for ever.
                while self.kept.views.len() > 400 {
                    self.kept.views.pop_first();
                }
            }
            None => self.kept.view = v,
        }
        self.arrange();
        self.save();
    }
    fn save(&mut self) {
        self.asks.retain(|a| !matches!(a, Ask::Save(_)));
        self.asks.push(Ask::Save(serde_json::to_string(&self.kept).unwrap_or_default()));
    }

    pub fn hear(&mut self, m: Msg, now: f64) {
        match m {
            Msg::Listed { tab, gen, result } => {
                let is_left = self.tabs.iter().position(|t| t.id == tab && t.gen == gen);
                let is_right = self.right.as_ref().is_some_and(|t| t.id == tab && t.gen == gen);
                if is_left.is_none() && !is_right {
                    return;
                }
                let (prev_on, prev_pane) = (self.on, self.active_pane);
                let active_tab = if let Some(n) = is_left {
                    self.on = n;
                    self.active_pane = 0;
                    prev_pane == 0 && n == prev_on
                } else {
                    self.active_pane = 1;
                    prev_pane == 1
                };
                let other = {
                    let t = self.tab();
                    t.loading = false;
                    match result {
                        Ok(v) => {
                            if t.all.is_empty() {
                                t.came = now;
                            }
                            let same: HashMap<&str, (i64, u64)> = v.iter().map(|e| (e.path.as_str(), (e.modified, e.size))).collect();
                            let other: HashSet<String> = t.all.iter().filter(|e| same.get(e.path.as_str()).is_some_and(|x| *x != (e.modified, e.size))).map(|e| e.path.clone()).collect();
                            (t.all, t.error) = (v, None);
                            other
                        }
                        Err(e) => {
                            t.all.clear();
                            if t.place.is_archive() && is_encrypted_error(&e) {
                                t.encrypted_note = Some(e.clone());
                            }
                            t.error = Some(e);
                            HashSet::new()
                        }
                    }
                };
                if !other.is_empty() {
                    self.pics.retain(|k, _| !other.contains(&k.of));
                    self.films.retain(|k, _| !other.contains(k));
                    self.skims.retain(|s| !other.contains(&s.path));
                }
                self.arrange();
                self.choose_wanted(now, active_tab);
                self.on = prev_on.min(self.tabs.len() - 1);
                self.active_pane = if self.right.is_some() { prev_pane } else { 0 };
            }
            Msg::Found { tab, gen, found, done } => {
                let is_left = self.tabs.iter().position(|t| t.id == tab && t.gen == gen);
                let is_right = self.right.as_ref().is_some_and(|t| t.id == tab && t.gen == gen);
                if is_left.is_none() && !is_right {
                    return;
                }
                let (prev_on, prev_pane) = (self.on, self.active_pane);
                if let Some(n) = is_left {
                    self.on = n;
                    self.active_pane = 0;
                } else {
                    self.active_pane = 1;
                }
                let t = self.tab();
                t.all.extend(found);
                t.searching = !done;
                self.arrange();
                self.on = prev_on.min(self.tabs.len() - 1);
                self.active_pane = if self.right.is_some() { prev_pane } else { 0 };
            }
            Msg::Film(path, film) => {
                self.films.insert(path, film);
            }
            Msg::Frame { path, n, picture } => {
                if let Some(p) = self.skims.iter_mut().find(|s| s.path == path).and_then(|s| s.pictures.get_mut(n)) {
                    *p = Some(picture);
                }
            }
            Msg::Picture(k, p) => {
                self.pics.insert(k, (p, true));
            }
            Msg::Sides { spots, drives, recent, user } => {
                (self.spots, self.drives, self.recent, self.user) = (spots, drives, recent, user);
            }
            Msg::Changed(p) => {
                self.texts.clear();
                self.text_use.clear();
                if self.t().place.watch_dir().is_some_and(|x| x.eq_ignore_ascii_case(&p)) && self.t().query.is_empty() {
                    self.refresh();
                }
                if self.other_tab().is_some_and(|t| t.place.watch_dir().is_some_and(|x| x.eq_ignore_ascii_case(&p)) && t.query.is_empty()) {
                    self.refresh_inactive();
                }
            }
            Msg::Progress { id, done, total, current } => {
                if let Some(op) = self.active_ops.iter_mut().find(|o| o.id == id) {
                    op.done = done;
                    op.total = total;
                    op.current = current;
                } else {
                    self.active_ops.push(ActiveOp { id, label: tr("Working…"), started: now, done, total, current });
                }
            }
            Msg::Conflict { id, path, is_dir } => {
                self.conflict = Some(ConflictPrompt { id, path, is_dir, apply_all: false, born: now });
            }
            Msg::Done { id, made, undo, error } => {
                self.active_ops.retain(|o| o.id != id);
                if self.conflict.as_ref().is_some_and(|c| c.id == id) {
                    self.conflict = None;
                }
                let src_paths = self.op_paths.remove(&id).unwrap_or_default();
                let mode = self.op_modes.remove(&id).unwrap_or(OpMode::Normal { cut_paste: std::mem::take(&mut self.cut_paste) });
                match mode {
                    OpMode::Normal { cut_paste } => {
                        if cut_paste && !made.is_empty() && matches!(undo.as_ref(), Some(Op::Back { .. })) {
                            self.cut.clear();
                            self.asks.push(Ask::ClearClip);
                        }
                        if let Some(u) = undo {
                            self.redo.clear();
                            self.undo.push(u);
                        }
                    }
                    OpMode::Undo => {
                        if let Some(r) = undo {
                            self.redo.push(r);
                        }
                    }
                    OpMode::Redo => {
                        if let Some(u) = undo {
                            self.undo.push(u);
                        }
                    }
                }
                if let Some(e) = error {
                    if is_sharing_violation(&e) {
                        if let Some(locked) = src_paths.into_iter().next() {
                            self.asks.push(Ask::Lockers(locked));
                        }
                    }
                    if self.t().place.is_archive() && is_encrypted_error(&e) {
                        self.tab().encrypted_note = Some(e.clone());
                    }
                    self.say = Some((e, now, true));
                } else if !made.is_empty() && self.t().place.is_archive() && made.iter().all(|m| pack::parse_entry_path(m).is_none()) {
                    let msg = if made.len() == 1 { trf!("Extracted to {}", name_of(&made[0])) } else { trf!("Extracted {} items", made.len()) };
                    self.say = Some((msg, now, false));
                }
                if !made.is_empty() {
                    if self.t().place.is_archive() && made.iter().all(|m| pack::parse_entry_path(m).is_none()) {
                        if let Some(other) = self.other_tab_mut() {
                            other.want = made;
                        }
                    } else {
                        self.tab().want = made;
                    }
                }
                self.refresh();
                self.refresh_inactive();
                self.asks.push(Ask::Sides);
            }
            Msg::Glance(p, t) => {
                if self.glance_code.as_ref().is_some_and(|(k, _)| k == &p) {
                    self.glance_code = None;
                }
                if self.glance_csv.as_ref().is_some_and(|(k, _)| k == &p) {
                    self.glance_csv = None;
                }
                if let Some(pos) = self.text_use.iter().position(|x| x == &p) {
                    self.text_use.remove(pos);
                }
                while self.texts.len() >= MAX_TEXTS {
                    if let Some(old) = self.text_use.pop_front() {
                        self.texts.remove(&old);
                    } else {
                        break;
                    }
                }
                self.text_use.push_back(p.clone());
                self.texts.insert(p, t);
            }
            Msg::Diff(diff_lines) => {
                if let Some((GlanceTarget::Diff { lines, .. }, _)) = &mut self.glance {
                    *lines = Some(diff_lines);
                }
            }
            Msg::PdfPage { path, page, total, picture } => {
                if let Some(pg) = &mut self.pdf_glance {
                    if pg.path == path && pg.page == page {
                        pg.total = total;
                        pg.picture = picture;
                        pg.loading = false;
                    }
                }
            }
            Msg::GitInfo(dir, info) => {
                let key = dir.to_lowercase();
                if let Some(pos) = self.git_info_use.iter().position(|x| x == &key) {
                    self.git_info_use.remove(pos);
                }
                while self.git_info.len() >= MAX_GIT_INFO {
                    if let Some(old) = self.git_info_use.pop_front() {
                        self.git_info.remove(&old);
                    } else {
                        break;
                    }
                }
                self.git_info_use.push_back(key.clone());
                self.git_info.insert(key, info);
            }
            Msg::Fetched(path, r) => {
                self.fetching.remove(&path);
                match r {
                    Ok(()) => {
                        for t in self.tabs.iter_mut().chain(&mut self.right) {
                            t.all.iter_mut().filter(|e| e.path == path).for_each(|e| e.online = false);
                        }
                        self.pics.retain(|k, _| k.of != path);
                        self.pic_use.retain(|k| k.of != path);
                        if self.glance.as_ref().is_some_and(|(g, _)| matches!(g, GlanceTarget::Single(p) if *p == path)) {
                            self.look_at(&path, now - 1.0);
                        }
                    }
                    Err(e) => self.say = Some((e, now, false)),
                }
            }
            Msg::Duplicates { dir, groups, online } => {
                let mut checked = HashSet::new();
                for g in &groups {
                    for p in g.paths.iter().skip(1) {
                        checked.insert(p.clone());
                    }
                }
                let born = self.dup_modal.as_ref().map_or(now, |m| m.born);
                self.dup_modal = Some(DupModal { dir, scanning: false, groups, online, checked, born, scroll: Scroll::default() });
            }
            Msg::Checksums { path, sha256, sha512 } => {
                self.checksum_pending.remove(&path);
                if let Some(pos) = self.checksum_use.iter().position(|x| x == &path) {
                    self.checksum_use.remove(pos);
                }
                while self.checksums.len() >= MAX_CHECKSUMS {
                    if let Some(old) = self.checksum_use.pop_front() {
                        self.checksums.remove(&old);
                    } else {
                        break;
                    }
                }
                self.checksum_use.push_back(path.clone());
                self.checksums.insert(path, (sha256, sha512));
            }
            Msg::FolderSizes { path, mut sizes } => {
                sizes.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| natural(&a.0, &b.0)));
                if self.size_scanning.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(&path)) {
                    self.size_scanning = None;
                }
                if let Some(pos) = self.folder_size_use.iter().position(|x| x.eq_ignore_ascii_case(&path)) {
                    self.folder_size_use.remove(pos);
                }
                while self.folder_sizes.len() >= MAX_FOLDER_SIZES {
                    if let Some(old) = self.folder_size_use.pop_front() {
                        self.folder_sizes.remove(&old);
                    } else {
                        break;
                    }
                }
                let key = path.to_lowercase();
                self.folder_size_use.push_back(key.clone());
                self.folder_sizes.insert(key, sizes.clone());
                self.show_sizes = Some(path.clone());
                // Also update matching folder entry sizes in visible tabs.
                let hidden = self.kept.hidden;
                let ends = self.wish.as_ref().and_then(Wish::ends);
                let now_local = self.now;
                let tags = self.kept.tags.clone();
                let apply_sizes = |t: &mut Tab| {
                    if t.place.path().is_some_and(|p| p.eq_ignore_ascii_case(&path)) {
                        for e in &mut t.all {
                            if e.dir {
                                if let Some((_, sz)) = sizes.iter().find(|(n, _)| n.eq_ignore_ascii_case(&e.name) || n.eq_ignore_ascii_case(&e.path)) {
                                    e.size = *sz;
                                }
                            }
                        }
                        Self::arrange_tab(t, hidden, ends.as_deref(), now_local, &tags);
                    }
                };
                for t in &mut self.tabs {
                    apply_sizes(t);
                }
                if let Some(r) = &mut self.right {
                    apply_sizes(r);
                }
            }
            Msg::Lockers(path, lockers) => {
                self.locker_modal = Some(LockerModal { path, lockers, born: now, scroll: Scroll::default() });
            }
            Msg::Users(path, users) => {
                if let Some(m) = self.format_modal.as_mut().filter(|m| m.drive.path == path) {
                    m.users = Some(users);
                }
            }
            Msg::Wish(w) => {
                if w.mode == WishKind::Save {
                    let entry = self.mem.boxes.entry(id(SAVE_NAME)).or_default();
                    if entry.text.is_empty() && !w.name.is_empty() {
                        *entry = TextBox::new(&w.name);
                    }
                    self.save_name = entry.text.clone();
                }
                self.wish = Some(w);
                self.arrange();
            }
            Msg::Clip { files, cut } => (self.can_paste, self.cut) = (files, cut.into_iter().collect()),
        }
    }
    fn choose_wanted(&mut self, now: f64, active: bool) {
        let t = self.tab();
        let want = std::mem::take(&mut t.want);
        if want.is_empty() {
            return;
        }
        let same = |a: &str, b: &str| a.trim_end_matches('\\').eq_ignore_ascii_case(b.trim_end_matches('\\'));
        let hits: Vec<usize> = (0..t.shown.len()).filter(|n| want.iter().any(|w| same(w, &t.all[t.shown[*n]].path))).collect();
        let Some(first) = hits.first().copied() else {
            // It may not have been written yet.
            if now - t.came < 3.0 {
                t.want = want;
            }
            return;
        };
        t.chosen = hits.iter().map(|n| t.all[t.shown[*n]].path.clone()).collect();
        (t.at, t.anchor) = (Some(first), first);
        if active {
            if std::mem::take(&mut t.rename) {
                self.start_rename_inner(true);
            }
            self.bring(first);
        }
    }
    /// Where a drop at this point would go: a real folder, or an archive target (`archive.zip::inner`).
    pub fn target(&self, x: f32, y: f32, size: (f32, f32)) -> Option<String> {
        let l = self.layout(size);
        if l.side.contains(x, y) {
            return self.side_rows(l.side).into_iter().find(|(r, _, _)| r.offset(0.0, -self.side_scroll.at).contains(x, y)).and_then(|(_, p, _)| match p {
                Place::Folder(p) => Some(p),
                _ => None,
            });
        }
        let item_drop = |tab: &Tab, n: usize| -> Option<String> {
            let e = tab.entry(n).filter(|e| !tab.chosen.contains(&e.path))?;
            if e.dir {
                if let Some((a, inner)) = pack::parse_entry_path(&e.path) {
                    return pack::is_writable_archive(a).then(|| pack::archive_target(a, inner));
                }
                return Some(e.path.clone());
            }
            if !tab.place.is_archive() && pack::is_writable_archive(&e.name) {
                return Some(pack::archive_target(&e.path, ""));
            }
            None
        };
        if let Some(right_tab) = &self.right {
            let (left_tab, right_list, left_list) = (&self.tabs[self.on], l.right_list, l.left_list);
            for (tab, list) in [(left_tab, left_list), (right_tab, right_list)] {
                if list.contains(x, y) {
                    if let Some(n) = self.item_at_in(list, tab, x, y) {
                        if let Some(t) = item_drop(tab, n) {
                            return Some(t);
                        }
                    }
                    return tab.place.drop_target();
                }
            }
            return None;
        }
        if let Some(n) = self.item_at(&l, x, y) {
            if let Some(t) = item_drop(self.t(), n) {
                return Some(t);
            }
        }
        l.list.contains(x, y).then(|| self.t().place.drop_target()).flatten()
    }
    pub fn drop_over(&mut self, target: Option<String>) {
        if target.is_none() {
            self.cut_paste = false;
        }
        self.over = target;
    }

    // What can be done.

    fn act(&mut self, d: Do, ui: &mut Ui) {
        if self.wish.is_some()
            && matches!(
                d,
                Do::Delete
                    | Do::Forever
                    | Do::Cut
                    | Do::Rename
                    | Do::NewFile(_)
                    | Do::Zip
                    | Do::Unzip
                    | Do::ArchiveExtractAll
                    | Do::ArchiveExtractSelected
                    | Do::FindDuplicates
                    | Do::TagMenu(_)
                    | Do::ToggleTag(_)
                    | Do::ClearTags
                    | Do::Restore
                    | Do::EmptyBin
                    | Do::Paste
                    | Do::Undo
                    | Do::Redo
                    | Do::Format(_)
            )
        {
            return;
        }
        let now = ui.i.now;
        let paths = self.t().paths();
        let dir = self.t().place.path().map(str::to_string);
        let place = self.t().place.clone();
        let arch = place.archive_parts().map(|(a, i)| (a.to_string(), i.to_string()));
        match d {
            Do::Open => self.open(false, now, &mut ui.out.cmds),
            Do::OpenTab => self.open(true, now, &mut ui.out.cmds),
            Do::Of(n) => {
                if let Some(w) = &mut self.wish {
                    w.kind = n;
                }
                self.arrange();
            }
            Do::OpenWindow => {
                for e in self.t().chosen().into_iter().cloned().collect::<Vec<_>>() {
                    if let Some((a, inner)) = pack::parse_entry_path(&e.path) {
                        if e.dir {
                            self.asks.push(Ask::Window(Place::archive(a, inner)));
                        }
                    } else if e.dir {
                        self.asks.push(Ask::Window(Place::Folder(e.path)));
                    } else if pack::is_archive_ext(&e.name) {
                        self.asks.push(Ask::Window(Place::archive(e.path, "")));
                    }
                }
            }
            Do::Cut | Do::Copy if !paths.is_empty() && place != Place::Bin && !place.is_archive() => {
                let cut = d == Do::Cut;
                self.cut = if cut { paths.iter().cloned().collect() } else { HashSet::new() };
                self.can_paste = true;
                self.asks.push(Ask::Clip { paths, cut });
            }
            Do::Paste => {
                if let Some(into) = place.drop_target() {
                    self.cut_paste = !self.cut.is_empty() && !place.is_archive();
                    self.asks.push(Ask::Paste { into });
                }
            }
            Do::Rename => self.start_rename(),
            Do::Delete | Do::Forever if arch.is_some() => {
                let (archive, _) = arch.unwrap();
                if pack::is_writable_archive(&archive) && !paths.is_empty() {
                    let entries: Vec<String> = paths.iter().filter_map(|p| pack::parse_entry_path(p).map(|(_, i)| i.to_string())).collect();
                    if !entries.is_empty() {
                        self.cut_paste = false;
                        self.emit_op(Op::ZipDelete { archive, entries }, OpMode::Normal { cut_paste: false }, tr("Removing from archive…"), now);
                    }
                }
            }
            Do::Delete if !paths.is_empty() => {
                self.cut_paste = false;
                self.emit_op(Op::Delete { paths, forever: place == Place::Bin }, OpMode::Normal { cut_paste: false }, tr("Deleting…"), now);
            }
            Do::Forever if !paths.is_empty() => {
                self.cut_paste = false;
                self.emit_op(Op::Delete { paths, forever: true }, OpMode::Normal { cut_paste: false }, tr("Deleting…"), now);
            }
            Do::Restore => {
                let pairs = self.t().chosen().into_iter().filter(|e| !e.from.is_empty()).map(|e| (e.path.clone(), join(&e.from, &e.name))).collect();
                self.cut_paste = false;
                self.emit_op(Op::Back { pairs }, OpMode::Normal { cut_paste: false }, tr("Restoring…"), now);
            }
            Do::EmptyBin => self.asks.push(Ask::EmptyBin),
            Do::NewFolder => {
                if let Some((archive, inner)) = arch {
                    if pack::is_writable_archive(&archive) {
                        self.tab().rename = true;
                        self.cut_paste = false;
                        self.emit_op(Op::ZipNewFolder { archive, inner }, OpMode::Normal { cut_paste: false }, tr("Creating folder…"), now);
                    }
                } else if let Some(into) = dir {
                    self.tab().rename = true;
                    self.cut_paste = false;
                    self.emit_op(Op::NewFolder { into }, OpMode::Normal { cut_paste: false }, tr("Creating…"), now);
                }
            }
            Do::NewFile(name) => {
                if let Some(into) = dir {
                    self.tab().rename = true;
                    self.cut_paste = false;
                    self.emit_op(Op::NewFile { into, name: name.into() }, OpMode::Normal { cut_paste: false }, tr("Creating…"), now);
                }
            }
            Do::Zip => {
                if let (Some(into), false) = (dir, paths.is_empty()) {
                    self.cut_paste = false;
                    self.emit_op(Op::Zip { paths, into }, OpMode::Normal { cut_paste: false }, tr("Compressing…"), now);
                }
            }
            Do::Unzip => {
                for path in paths {
                    if let Some(into) = parent_of(&path) {
                        self.cut_paste = false;
                        self.emit_op(Op::Unzip { path, into }, OpMode::Normal { cut_paste: false }, tr("Extracting…"), now);
                    }
                }
            }
            Do::ArchiveExtractAll => {
                if let Some((archive, _)) = arch {
                    let into = self.other_dir().or_else(|| parent_of(&archive));
                    if let Some(into) = into {
                        self.cut_paste = false;
                        self.emit_op(Op::ZipExtract { archive, entries: vec![], into }, OpMode::Normal { cut_paste: false }, tr("Extracting…"), now);
                    }
                }
            }
            Do::ArchiveExtractSelected => {
                if let Some((archive, _)) = arch {
                    let entries: Vec<String> = paths.iter().filter_map(|p| pack::parse_entry_path(p).map(|(_, i)| i.to_string())).collect();
                    let into = self.other_dir().or_else(|| parent_of(&archive));
                    if let (Some(into), false) = (into, entries.is_empty()) {
                        self.cut_paste = false;
                        self.emit_op(Op::ZipExtract { archive, entries, into }, OpMode::Normal { cut_paste: false }, tr("Extracting…"), now);
                    }
                }
            }
            Do::ArchiveOpenFolder => {
                if let Some((archive, _)) = arch {
                    if let Some(up) = parent_of(&archive) {
                        self.go(Place::Folder(up), now);
                        self.tab().want = vec![archive];
                    }
                }
            }
            Do::CopyPath => {
                let list = if paths.is_empty() { place.display_path().into_iter().collect() } else { paths };
                self.asks.push(Ask::Say(list.iter().map(|p| format!("\"{p}\"")).collect::<Vec<_>>().join("\r\n")));
            }
            Do::Pin(p) => {
                if !self.kept.pins.iter().any(|x| x.eq_ignore_ascii_case(&p)) {
                    self.kept.pins.push(p);
                    self.save();
                }
            }
            Do::Unpin(p) => {
                self.kept.pins.retain(|x| !x.eq_ignore_ascii_case(&p));
                self.save();
            }
            Do::Properties => {
                let list = if paths.is_empty() { dir.into_iter().collect() } else { paths };
                self.asks.push(Ask::Properties(list));
            }
            Do::Terminal(admin) => {
                let one = self.t().chosen().first().filter(|e| e.dir).map(|e| e.path.clone());
                if let Some(dir) = one.or(dir) {
                    self.asks.push(Ask::Terminal { dir, admin });
                }
            }
            Do::More => self.asks.push(Ask::More { paths, dir: dir.unwrap_or_default(), at: ui.i.mouse }),
            Do::By(by) => self.set_view(|v| (v.by, v.down) = (by, if v.by == by { !v.down } else { matches!(by, By::Date | By::Size) })),
            Do::Turn => self.set_view(|v| v.down ^= true),
            Do::Look(look, icon) => self.set_view(|v| (v.look, v.icon) = (look, if look == Look::Icons { icon } else { v.icon })),
            Do::Hidden => {
                self.kept.hidden ^= true;
                self.arrange();
                self.save();
            }
            Do::Undo => {
                if let Some(op) = self.undo.pop() {
                    self.cut_paste = false;
                    self.emit_op(op, OpMode::Undo, tr("Undoing…"), now);
                }
            }
            Do::Redo => {
                if let Some(op) = self.redo.pop() {
                    self.cut_paste = false;
                    self.emit_op(op, OpMode::Redo, tr("Redoing…"), now);
                }
            }
            Do::All if self.one() => {}
            Do::All => {
                let t = self.tab();
                t.chosen = t.shown.iter().map(|i| t.all[*i].path.clone()).collect();
            }
            Do::Refresh => {
                self.pics.clear();
                self.refresh();
            }
            Do::Show => {
                if let Some(e) = self.t().chosen().first().map(|e| e.path.clone()) {
                    if let Some((a, inner)) = pack::parse_entry_path(&e) {
                        let parent = pack::inner_parent(inner).unwrap_or_default();
                        self.go(Place::archive(a, parent), now);
                        self.tab().want = vec![e];
                    } else if let Some(up) = parent_of(&e) {
                        self.go(Place::Folder(up), now);
                        self.tab().want = vec![e];
                    }
                }
            }
            Do::Go(p) => self.go(p, now),
            Do::TabOf(p) => self.add_tab(p, now),
            Do::ToggleSplit => self.toggle_split(now),
            Do::CopyToOther => {
                if let Some((archive, _)) = arch {
                    if let Some(into) = self.other_dir() {
                        let entries: Vec<String> = paths.iter().filter_map(|p| pack::parse_entry_path(p).map(|(_, i)| i.to_string())).collect();
                        if !entries.is_empty() {
                            self.cut_paste = false;
                            self.emit_op(Op::ZipExtract { archive, entries, into }, OpMode::Normal { cut_paste: false }, tr("Extracting…"), now);
                        }
                    }
                } else if let Some((dst_archive, dst_inner)) = self.other_writable_archive() {
                    if !paths.is_empty() && place != Place::Bin {
                        self.cut_paste = false;
                        self.emit_op(Op::ZipAdd { archive: dst_archive, inner: dst_inner, paths }, OpMode::Normal { cut_paste: false }, tr("Adding to archive…"), now);
                    }
                } else if let Some(into) = self.other_dir() {
                    if !paths.is_empty() && place != Place::Bin {
                        self.cut_paste = false;
                        self.emit_op(Op::Copy { from: paths, into }, OpMode::Normal { cut_paste: false }, tr("Copying…"), now);
                    }
                }
            }
            Do::MoveToOther => {
                if let Some(into) = self.other_dir() {
                    if !paths.is_empty() && place != Place::Bin && !place.is_archive() {
                        self.cut_paste = false;
                        self.emit_op(Op::Move { from: paths, into }, OpMode::Normal { cut_paste: false }, tr("Moving…"), now);
                    }
                }
            }
            Do::Checksums(path) => {
                self.kept.pane = true;
                self.save();
                self.request_checksums(&path);
            }
            Do::FolderSizes(path) => {
                self.size_scanning = Some(path.clone());
                self.asks.push(Ask::FolderSizes(path));
            }
            Do::FindDuplicates => {
                if let Some(d) = dir {
                    self.dup_modal = Some(DupModal { dir: d.clone(), scanning: true, groups: vec![], online: 0, checked: HashSet::new(), born: now, scroll: Scroll::default() });
                    self.asks.push(Ask::FindDuplicates(d));
                }
            }
            Do::TagMenu(at) => {
                if !paths.is_empty() {
                    let mut items: Vec<Item<Do>> = self
                        .kept
                        .tags
                        .defs
                        .iter()
                        .map(|def| {
                            let all_have = paths.iter().all(|p| self.kept.tags.has_tag(p, &def.id));
                            Item::new(if all_have { g::CHECK } else { ' ' }, &def.name, Do::ToggleTag(def.id.clone()))
                        })
                        .collect();
                    let any_tagged = paths.iter().any(|p| !self.kept.tags.tags_of(p).is_empty());
                    if any_tagged {
                        items.push(Item::new(g::CLOSE, tr("Clear tags"), Do::ClearTags).apart());
                    }
                    self.menu = Some((Menu::new(at, items, now), "tags".into()));
                }
            }
            Do::ToggleTag(tag_id) => {
                if !paths.is_empty() {
                    let all_have = paths.iter().all(|p| self.kept.tags.has_tag(p, &tag_id));
                    for p in &paths {
                        let has = self.kept.tags.has_tag(p, &tag_id);
                        if (all_have && has) || (!all_have && !has) {
                            self.kept.tags.toggle(p, &tag_id);
                        }
                    }
                    self.save();
                    self.arrange();
                }
            }
            Do::ClearTags => {
                if !paths.is_empty() {
                    let mut changed = false;
                    for p in &paths {
                        let existing: Vec<String> = self.kept.tags.tags_of(p).to_vec();
                        for t in existing {
                            self.kept.tags.toggle(p, &t);
                            changed = true;
                        }
                    }
                    if changed {
                        self.save();
                        self.arrange();
                    }
                }
            }
            Do::Lockers(path) => {
                self.asks.push(Ask::Lockers(path));
            }
            Do::CloseTab(n) => self.close_tab(n, &mut ui.out.cmds),
            Do::Reopen => self.reopen_tab(now),
            Do::OwnIcons => {
                self.kept.own_icons ^= true;
                self.save();
            }
            Do::KeepTabs => {
                self.kept.reopen ^= true;
                self.save();
            }
            Do::CloseOthers(n) => {
                let t = self.tabs.remove(n);
                for (k, other) in std::mem::take(&mut self.tabs).into_iter().enumerate() {
                    self.put_by(k, other);
                }
                self.tabs = vec![t];
                self.on = 0;
                self.active_pane = 0;
                self.arrive_again();
            }
            Do::Format(path) => {
                if let Some(drive) = self.drives.iter().find(|d| d.path == path && !d.volume.is_empty()).cloned() {
                    self.asks.push(Ask::Users(path));
                    self.format_modal = Some(FormatModal { drive, users: None, born: now });
                }
            }
            Do::PropertiesOf(path) => self.asks.push(Ask::Properties(vec![path])),
            Do::MoreOf(path) => self.asks.push(Ask::More { dir: path.clone(), paths: vec![path], at: ui.i.mouse }),
            _ => {}
        }
    }
    /// Nobody can format a disk while a window of ours has a folder of it open.
    pub fn leave(&mut self, disk: &str, now: f64) {
        let disk = disk.to_lowercase();
        let on = |p: &str| p.to_lowercase().starts_with(&disk);
        let there = |p: &Place| match p {
            Place::Folder(f) => on(f),
            Place::Archive { archive, .. } => on(archive),
            _ => false,
        };
        if self.glance.as_ref().is_some_and(|(g, _)| matches!(g, GlanceTarget::Single(p) if on(p)) || matches!(g, GlanceTarget::Diff { .. })) {
            (self.glance, self.pdf_glance) = (None, None);
        }
        let here = there(&self.t().place);
        for n in 0..self.tabs.len() {
            if there(&self.tabs[n].place) {
                self.tabs[n] = Tab { loading: false, ..self.make_tab(Place::Pc, now) };
            }
        }
        if self.right.as_ref().is_some_and(|t| there(&t.place)) {
            self.right = Some(Tab { loading: false, ..self.make_tab(Place::Pc, now) });
        }
        if here {
            self.arrive();
        }
    }
    fn request_checksums(&mut self, path: &str) {
        if !self.checksums.contains_key(path) && self.checksum_pending.insert(path.to_string()) {
            self.asks.push(Ask::Checksums(path.to_string()));
        }
    }
    fn open(&mut self, tab: bool, now: f64, cmds: &mut Vec<Cmd>) {
        let v: Vec<Entry> = self.t().chosen().into_iter().cloned().collect();
        let bin = self.t().place == Place::Bin;
        let in_archive = self.t().place.is_archive();
        if bin {
            return self.asks.push(Ask::Properties(v.into_iter().map(|e| e.path).take(1).collect()));
        }
        if self.wish.is_some() {
            if !tab {
                if v.len() == 1 && v[0].dir {
                    return self.go(Place::Folder(v[0].path.clone()), now);
                }
                let files = self.answer();
                if !files.is_empty() {
                    self.hand_over(files, cmds);
                }
                return;
            }
            for e in v {
                if e.dir {
                    self.add_tab(Place::Folder(e.path), now);
                }
            }
            return;
        }
        let open_place = |e: &Entry| -> Option<Place> {
            if let Some((a, inner)) = pack::parse_entry_path(&e.path) {
                e.dir.then(|| Place::archive(a, inner))
            } else if e.dir {
                Some(Place::Folder(e.path.clone()))
            } else if !in_archive && pack::is_archive_ext(&e.name) {
                Some(Place::archive(e.path.clone(), ""))
            } else {
                None
            }
        };
        if v.len() == 1 && !tab {
            if let Some(next_place) = open_place(&v[0]) {
                return self.go(next_place, now);
            }
        }
        let mut files: Vec<String> = Vec::new();
        for e in v {
            if let Some(p) = open_place(&e) {
                self.add_tab(p, now);
            } else {
                files.push(e.path);
            }
        }
        if !files.is_empty() {
            self.asks.push(Ask::Open(files));
        }
    }
    fn start_rename(&mut self) {
        self.start_rename_inner(false);
    }
    fn start_rename_inner(&mut self, allow_in_picker: bool) {
        if (!allow_in_picker && self.wish.is_some()) || self.t().place == Place::Bin || (self.t().place.is_archive() && !self.t().place.is_writable_archive()) {
            return;
        }
        let chosen: Vec<Entry> = self.t().chosen().into_iter().cloned().collect();
        if chosen.len() > 1 && !self.t().place.is_archive() {
            let selected_set: HashSet<&str> = chosen.iter().map(|e| e.path.as_str()).collect();
            let other_existing: Vec<String> = self.t().all.iter().filter(|e| !selected_set.contains(e.path.as_str())).map(|e| e.name.clone()).collect();
            let names: Vec<String> = chosen.iter().map(|e| e.name.clone()).collect();
            let paths: Vec<String> = chosen.into_iter().map(|e| e.path).collect();
            for k in [BR_FIND, BR_REPLACE, BR_PREFIX, BR_SUFFIX, BR_PATTERN] {
                self.mem.boxes.insert(id(k), TextBox::default());
            }
            self.mem.focus = Some(id(BR_FIND));
            self.batch_rename = Some(BatchRenameModal { paths, names, other_existing, spec: RenameSpec::default(), born: -1.0, scroll: Scroll::default() });
            return;
        }
        let Some(e) = chosen.into_iter().next() else { return };
        let stem = if e.dir { e.name.chars().count() } else { e.name.rfind('.').filter(|i| *i > 0).map_or(e.name.chars().count(), |i| e.name[..i].chars().count()) };
        let mut b = TextBox::new(&e.name);
        (b.anchor, b.caret) = (0, stem);
        self.mem.boxes.insert(id(NAME), b);
        self.mem.focus = Some(id(NAME));
        self.rename = Some((e.path, false));
    }
    fn end_rename(&mut self, keep: bool, now: f64) {
        let Some((path, _)) = self.rename.take() else { return };
        if self.mem.focus == Some(id(NAME)) {
            self.mem.focus = None;
        }
        let name = self.mem.boxes.get(&id(NAME)).map_or(String::new(), |b| b.text.trim().to_string());
        if let Some((archive, entry)) = pack::parse_entry_path(&path) {
            if !pack::is_writable_archive(archive) {
                return;
            }
            let old_name = entry.rsplit('/').next().unwrap_or(entry);
            if keep && !name.is_empty() && name != old_name {
                if let Some(e) = words::bad_name(&name) {
                    self.say = Some((e.into(), now, true));
                } else {
                    self.cut_paste = false;
                    self.emit_op(Op::ZipRename { archive: archive.to_string(), entry: entry.to_string(), name }, OpMode::Normal { cut_paste: false }, tr("Renaming…"), now);
                }
            }
            return;
        }
        if keep && name != name_of(&path) {
            if let Some(e) = words::bad_name(&name) {
                self.say = Some((e.into(), now, true));
            } else {
                self.cut_paste = false;
                self.emit_op(Op::Rename { path, name }, OpMode::Normal { cut_paste: false }, tr("Renaming…"), now);
            }
        }
    }
    fn menu_here(&mut self, at: (f32, f32), now: f64) {
        let v = self.t().chosen();
        let (n, one) = (v.len(), v.first().map(|e| (*e).clone()));
        let bin = self.t().place == Place::Bin;
        let in_archive = self.t().place.is_archive();
        let found = !self.t().query.is_empty();
        let dir = self.t().place.path().map(str::to_string);
        let picker = self.wish.is_some();
        let mut m: Vec<Item<Do>> = vec![];
        if bin {
            if n > 0 {
                m.push(Item::new(g::UNDO, tr("Restore"), Do::Restore).when(!picker));
                m.push(Item::new(g::DELETE, tr("Delete permanently"), Do::Forever).when(!picker).alarm());
                m.push(Item::new(g::INFO, tr("Properties"), Do::Properties).apart());
            } else {
                m.push(Item::new(g::DELETE, tr("Empty the Recycle Bin"), Do::EmptyBin).when(!picker && !self.t().all.is_empty()).alarm());
                m.push(Item::new(g::REFRESH, tr("Refresh"), Do::Refresh).keys("F5"));
            }
        } else if in_archive {
            let writable = self.t().place.is_writable_archive();
            if let Some(e) = one {
                m.push(Item::new(if e.dir { g::FOLDER } else { g::WINDOW }, tr("Open"), Do::Open).keys("Enter"));
                if e.dir {
                    m.push(Item::new(g::ADD, tr("Open in a new tab"), Do::OpenTab));
                }
                if found {
                    m.push(Item::new(g::FOLDER, tr("Open file location"), Do::Show));
                }
                m.push(Item::new(g::ZIP, if self.right.is_some() && self.other_dir().is_some() { tr("Extract to other pane") } else { tr("Extract selected") }, Do::ArchiveExtractSelected).apart());
                m.push(Item::new(g::ZIP, tr("Extract all"), Do::ArchiveExtractAll));
                if !picker {
                    m.push(Item::new(g::RENAME, tr("Rename"), Do::Rename).keys("F2").when(writable).apart());
                    m.push(Item::new(g::DELETE, tr("Delete from archive"), Do::Delete).keys("Del").when(writable).alarm());
                }
                m.push(Item::new(g::FOLDER, tr("Show archive in folder"), Do::ArchiveOpenFolder).apart());
            } else {
                m.push(Item::new(g::ZIP, tr("Extract all"), Do::ArchiveExtractAll));
                if !picker {
                    m.push(Item::new(g::NEW_FOLDER, tr("New folder"), Do::NewFolder).keys("Ctrl+Shift+N").when(writable).apart());
                    m.push(Item::new(g::PASTE, tr("Add copied files to archive"), Do::Paste).keys("Ctrl+V").when(self.can_paste && writable));
                }
                m.push(Item::new(g::REFRESH, tr("Refresh"), Do::Refresh).keys("F5").apart());
                m.push(Item::new(g::FOLDER, tr("Show archive in folder"), Do::ArchiveOpenFolder));
            }
        } else if let Some(e) = one {
            let is_arch = !e.dir && pack::is_archive_ext(&e.name);
            m.push(
                Item::new(
                    if e.dir {
                        g::FOLDER
                    } else if is_arch {
                        g::ZIP
                    } else {
                        g::WINDOW
                    },
                    if picker && !e.dir { tr("Choose") } else { tr("Open") },
                    Do::Open,
                )
                .keys("Enter"),
            );
            if e.dir || (is_arch && !picker) {
                m.push(Item::new(g::ADD, tr("Open in a new tab"), Do::OpenTab));
                if !picker {
                    m.push(Item::new(g::WINDOW, tr("Open in a new window"), Do::OpenWindow));
                }
            }
            if found || self.t().place.is_smart() {
                m.push(Item::new(g::FOLDER, tr("Open file location"), Do::Show));
            }
            if !picker {
                m.push(Item::new(g::PIN, tr("Tag…"), Do::TagMenu(at)).apart());
                m.push(Item::new(g::CUT, tr("Cut"), Do::Cut).keys("Ctrl+X").apart());
            }
            m.push(Item::new(g::COPY, tr("Copy"), Do::Copy).keys("Ctrl+C").apart());
            m.push(Item::new(g::LINK, tr("Copy as path"), Do::CopyPath).keys("Ctrl+Shift+C"));
            if !picker {
                m.push(Item::new(g::RENAME, if n > 1 { tr("Batch rename…") } else { tr("Rename") }, Do::Rename).keys("F2").apart());
                m.push(Item::new(g::DELETE, tr("Delete"), Do::Delete).keys("Del").alarm());
                if self.right.is_some() && (self.other_dir().is_some() || self.other_writable_archive().is_some()) {
                    m.push(Item::new(g::COPY, if self.other_writable_archive().is_some() { tr("Add to archive in other pane") } else { tr("Copy to other pane") }, Do::CopyToOther).apart());
                    if self.other_dir().is_some() {
                        m.push(Item::new(g::FORWARD, tr("Move to other pane"), Do::MoveToOther));
                    }
                }
                if !e.dir && n == 1 && pack::is_archive_ext(&e.name) {
                    m.push(Item::new(g::ZIP, tr("Extract here"), Do::Unzip).apart());
                } else {
                    m.push(Item::new(g::ZIP, tr("Compress to a ZIP file"), Do::Zip).apart());
                }
            }
            if !e.dir && n == 1 {
                m.push(Item::new(g::INFO, tr("Checksums (SHA-256 / SHA-512)"), Do::Checksums(e.path.clone())).apart());
            }
            if !picker && n == 1 {
                m.push(Item::new(g::LINK, tr("Who locks this?"), Do::Lockers(e.path.clone())));
            }
            if e.dir && n == 1 {
                m.push(if self.kept.pins.iter().any(|p| p.eq_ignore_ascii_case(&e.path)) {
                    Item::new(g::UNPIN, tr("Unpin from the sidebar"), Do::Unpin(e.path.clone()))
                } else {
                    Item::new(g::PIN, tr("Pin to the sidebar"), Do::Pin(e.path.clone()))
                });
                m.push(Item::new(g::TERMINAL, tr("Open in Terminal"), Do::Terminal(false)));
            }
            m.push(Item::new(g::INFO, tr("Properties"), Do::Properties).keys("Alt+Enter").apart());
            m.push(Item::new(g::MORE, tr("Show more options"), Do::More).keys("Shift+F10"));
        } else if dir.is_some() {
            m.push(Item::new(g::NEW_FOLDER, tr("New folder"), Do::NewFolder).keys("Ctrl+Shift+N"));
            if !picker {
                m.push(Item::new(g::FILE, tr("New text file"), Do::NewFile("New text file.txt")));
                m.push(Item::new(g::PASTE, tr("Paste"), Do::Paste).keys("Ctrl+V").when(self.can_paste).apart());
                m.push(Item::new(g::UNDO, tr("Undo"), Do::Undo).keys("Ctrl+Z").when(!self.undo.is_empty()));
                m.push(Item::new(g::FORWARD, tr("Redo"), Do::Redo).keys("Ctrl+Y").when(!self.redo.is_empty()));
            }
            m.push(Item::new(g::REFRESH, tr("Refresh"), Do::Refresh).keys("F5").apart());
            if let Some(d) = &dir {
                m.push(Item::new(g::SPEED, tr("Scan folder sizes"), Do::FolderSizes(d.clone())));
                if !picker {
                    m.push(Item::new(g::COPY, tr("Find duplicate files"), Do::FindDuplicates));
                }
            }
            m.push(Item::new(g::EYE, if self.kept.hidden { tr("Hide hidden files") } else { tr("Show hidden files") }, Do::Hidden).keys("Ctrl+H"));
            m.push(Item::new(g::TERMINAL, tr("Open in Terminal"), Do::Terminal(false)).apart());
            m.push(Item::new(g::SHIELD, tr("Terminal as administrator"), Do::Terminal(true)));
            m.push(Item::new(g::INFO, tr("Properties"), Do::Properties).apart());
            m.push(Item::new(g::MORE, tr("Show more options"), Do::More));
        } else {
            return;
        }
        self.menu = Some((Menu::new(at, m, now), "list".into()));
    }

    // Where things are.

    fn layout(&self, size: (f32, f32)) -> Layout {
        let all = rect(0.0, 0.0, size.0, size.1);
        let mut a = all.inset(10.0, 0.0);
        let tabs = a.cut_top(48.0);
        let bar = a.cut_top(44.0);
        a.cut_top(8.0);
        let status = a.cut_bottom(if self.wish.is_some() { 58.0 } else { 32.0 });
        let narrow = size.0 < 640.0;
        let side = a.cut_left(if narrow { 0.0 } else { self.kept.side });
        a.cut_left(if narrow { 0.0 } else { 8.0 });
        let pane = if self.kept.pane && size.0 > 860.0 { a.cut_right(272.0) } else { rect(a.right(), a.y, 0.0, a.h) };
        if pane.w > 0.0 {
            a.cut_right(8.0);
        }
        let card = a;
        let mut b = a;
        let tools = b.cut_top(46.0);
        if let Some(rt) = &self.right {
            let gap = 8.0;
            let hw = ((b.w - gap) * 0.5).max(80.0);
            let left_box = rect(b.x, b.y, hw, b.h);
            let right_box = rect(b.x + hw + gap, b.y, (b.w - hw - gap).max(80.0), b.h);
            let (left_head, left_list) = Self::pane_inner(left_box, &self.tabs[self.on]);
            let (right_head, right_list) = Self::pane_inner(right_box, rt);
            let (head, list) = if self.active_pane == 1 { (right_head, right_list) } else { (left_head, left_list) };
            Layout { tabs, bar, side, card, tools, head, list, left_box, left_head, left_list, right_box, right_head, right_list, pane, status }
        } else {
            let v = self.tabs[self.on].view;
            let special = matches!(self.tabs[self.on].place, Place::Home | Place::Pc) && self.tabs[self.on].query.is_empty();
            let head = if v.look == Look::Details && !special { b.cut_top(30.0) } else { rect(b.x, b.y, b.w, 0.0) };
            Layout {
                tabs,
                bar,
                side,
                card,
                tools,
                head,
                list: b,
                left_box: card,
                left_head: head,
                left_list: b,
                right_box: rect(card.right(), card.y, 0.0, card.h),
                right_head: rect(card.right(), card.y, 0.0, 0.0),
                right_list: rect(card.right(), card.y, 0.0, 0.0),
                pane,
                status,
            }
        }
    }
    fn pane_inner(mut box_r: Rect, t: &Tab) -> (Rect, Rect) {
        box_r.cut_top(28.0); // split-pane header bar
        let special = matches!(t.place, Place::Home | Place::Pc) && t.query.is_empty();
        let head = if t.view.look == Look::Details && !special { box_r.cut_top(30.0) } else { rect(box_r.x, box_r.y, box_r.w, 0.0) };
        (head, box_r)
    }
    /// Columns, and the size of a cell.
    fn grid_of(&self, list: Rect, t: &Tab) -> (usize, f32, f32) {
        let v = t.view;
        let room = (list.w - 22.0).max(40.0);
        let (w, h) = match v.look {
            Look::Details => (room, ROW),
            Look::Tiles => (248.0, 66.0),
            Look::Icons => (v.icon + 34.0, v.icon + 58.0),
        };
        let n = if v.look == Look::Details { 1 } else { ((room / w) as usize).max(1) };
        (n, room / n as f32, h)
    }
    fn grid(&self, list: Rect) -> (usize, f32, f32) {
        self.grid_of(list, self.t())
    }
    fn cell_in(&self, list: Rect, t: &Tab, n: usize) -> Rect {
        let (cols, w, h) = self.grid_of(list, t);
        rect(list.x + 8.0 + (n % cols) as f32 * w, list.y + 6.0 + (n / cols) as f32 * h - t.scroll.at, w, h)
    }
    fn cell(&self, list: Rect, n: usize) -> Rect {
        self.cell_in(list, self.t(), n)
    }
    fn item_at_in(&self, list: Rect, t: &Tab, x: f32, y: f32) -> Option<usize> {
        if !list.contains(x, y) {
            return None;
        }
        let (cols, w, h) = self.grid_of(list, t);
        let (cx, cy) = (((x - list.x - 8.0) / w).floor(), ((y - list.y - 6.0 + t.scroll.at) / h).floor());
        if cx < 0.0 || cy < 0.0 || cx as usize >= cols {
            return None;
        }
        let n = cy as usize * cols + cx as usize;
        // Next to an icon is not on it.
        let q = if t.view.look == Look::Details { 0.0 } else { 4.0 };
        (n < t.shown.len() && self.cell_in(list, t, n).inset(q, q.min(3.0)).contains(x, y)).then_some(n)
    }
    fn item_at(&self, l: &Layout, x: f32, y: f32) -> Option<usize> {
        self.item_at_in(l.list, self.t(), x, y)
    }
    fn bring(&mut self, n: usize) {
        self.tab().at = Some(n);
        self.bring = Some(n);
    }
    fn side_rows(&self, side: Rect) -> Vec<(Rect, Place, SideRow)> {
        let mut out = vec![];
        let mut y = side.y + 4.0;
        let mut add = |h: f32, p: Place, r: SideRow| {
            out.push((rect(side.x, y, side.w, h), p, r));
            y += h;
        };
        add(34.0, Place::Home, SideRow::Item(tr_ctx("Home|files", "Home").into(), g::HOME));
        add(28.0, Place::Home, SideRow::Head(tr("Pinned")));
        for s in &self.spots {
            add(32.0, Place::Folder(s.path.clone()), SideRow::Item(s.name.clone(), s.glyph));
        }
        for p in &self.kept.pins {
            add(32.0, Place::Folder(p.clone()), SideRow::Item(name_of(p).into(), g::FOLDER));
        }
        add(10.0, Place::Pc, SideRow::Head(""));
        add(34.0, Place::Pc, SideRow::Item(tr("This PC").into(), g::PC));
        for (n, d) in self.drives.iter().enumerate() {
            add(if d.total > 0 { 44.0 } else { 32.0 }, if d.foreign { Place::Pc } else { Place::Folder(d.path.clone()) }, SideRow::Drive(n));
        }
        add(12.0, Place::Pc, SideRow::Head(""));
        add(32.0, Place::Bin, SideRow::Item(tr("Recycle Bin").into(), g::DELETE));
        add(28.0, Place::Home, SideRow::Section(tr("Smart Collections"), SectionKind::Smart, self.smart_open));
        if self.smart_open {
            for (label, glyph, query) in [
                (tr("Large > 100 MB"), g::SPEED, tags::SmartQuery::LargeFiles(100 << 20)),
                (tr("Modified today"), g::CLOCK, tags::SmartQuery::ModifiedWithinSecs(86_400)),
                (tr("Archives"), g::ZIP, tags::SmartQuery::Archives),
                (tr("Images"), g::PICTURES, tags::SmartQuery::Images),
            ] {
                add(28.0, Place::Smart(query), SideRow::Item(label.into(), glyph));
            }
        }
        add(28.0, Place::Home, SideRow::Section(tr("Tags"), SectionKind::Tags, self.tags_open));
        if self.tags_open {
            for (idx, def) in self.kept.tags.defs.iter().enumerate() {
                add(26.0, Place::Smart(tags::SmartQuery::Tagged(def.id.clone())), SideRow::Tag(idx));
            }
        }
        out
    }

    // Drawing.

    /// `now` is the local time in seconds since 1970; the time of the input only counts.
    pub fn frame(&mut self, c: &mut dyn Canvas, i: &Input, p: &Palette, size: (f32, f32), scale: f32, now: i64) -> Out {
        (self.now, self.scale) = (now, scale);
        let mut mem = std::mem::take(&mut self.mem);
        let mut ui = Ui::new(c, i, &mut mem, p, size).with_scale(scale);
        if let Some(first) = self.skims.iter().map(|s| s.last + films::KEPT).reduce(f64::min) {
            self.skims.retain(|s| i.now - s.last < films::KEPT);
            ui.again(first.max(i.now + 0.5));
        }
        let above = self.menu.is_some()
            || self.format_modal.is_some()
            || self.glance.is_some()
            || self.conflict.is_some()
            || self.batch_rename.is_some()
            || self.locker_modal.is_some()
            || self.dup_modal.is_some();
        // Fields are part of `mem`, which is away while we draw; what starts a rename puts it back by hand.
        ui.live = !above;
        if !above && self.right.is_some() && (i.press[0] || i.release[1]) {
            let pre_l = self.layout(size);
            if self.active_pane == 0 && pre_l.right_box.contains(i.mouse.0, i.mouse.1) {
                self.switch_pane(1);
                ui.m.focus = None;
            } else if self.active_pane == 1 && pre_l.left_box.contains(i.mouse.0, i.mouse.1) {
                self.switch_pane(0);
                ui.m.focus = None;
            }
        }
        if !above {
            self.keys(&mut ui);
        }
        let l = self.layout(size);
        ui.glass();
        self.draw_tabs(&mut ui, l.tabs);
        self.draw_bar(&mut ui, l.bar);
        self.draw_side(&mut ui, l.side);
        ui.card(l.card, 16.0);
        self.draw_tools(&mut ui, l.tools);
        ui.c.fill(rect(l.card.x + 1.0, l.tools.bottom() - 1.0, l.card.w - 2.0, 1.0), 0.0, p.line.alpha(p.line.a * 0.7));
        if self.right.is_some() {
            ui.c.fill(rect((l.left_box.right() + l.right_box.x) * 0.5, l.left_box.y + 4.0, 1.0, l.left_box.h - 8.0), 0.0, p.line.alpha(p.line.a * 0.7));
            self.draw_pane_slot(&mut ui, &l, 0);
            self.draw_pane_slot(&mut ui, &l, 1);
        } else {
            let sizes_r = self.split_sizes_rect(l.list, self.t());
            let list_r = sizes_r.0;
            let l_adj = Layout { list: list_r, ..l };
            match (&self.t().place, self.t().query.is_empty()) {
                (Place::Home, true) => self.draw_home(&mut ui, list_r),
                (Place::Pc, true) => self.draw_pc(&mut ui, list_r),
                _ => self.draw_list_in(&mut ui, &l_adj, 0, true),
            }
            if let Some(sr) = sizes_r.1 {
                self.draw_folder_sizes(&mut ui, sr);
            }
        }
        if l.pane.w > 0.0 {
            self.draw_pane(&mut ui, l.pane);
        }
        self.draw_status(&mut ui, l.status);
        if l.side.w > 0.0 {
            self.drag_side(&mut ui, l.side);
        }
        self.draw_unglance(&mut ui, size);
        if self.glance.is_some() {
            ui.live = self.menu.is_none() && self.conflict.is_none() && self.batch_rename.is_none() && self.locker_modal.is_none() && self.dup_modal.is_none();
            self.draw_glance(&mut ui, size);
        }
        if self.conflict.is_some() {
            ui.live = self.menu.is_none();
            self.draw_conflict(&mut ui, size);
        }
        if self.batch_rename.is_some() {
            ui.live = self.menu.is_none();
            self.draw_batch_rename(&mut ui, size);
        }
        if self.locker_modal.is_some() {
            ui.live = self.menu.is_none();
            self.draw_lockers(&mut ui, size);
        }
        if self.dup_modal.is_some() {
            ui.live = self.menu.is_none();
            self.draw_duplicates(&mut ui, size);
        }
        if self.format_modal.is_some() {
            ui.live = self.menu.is_none();
            self.draw_format(&mut ui, size);
        }
        if let Some((mut m, of)) = self.menu.take() {
            ui.live = true;
            match m.run(&mut ui) {
                Picked::Nothing => self.menu = Some((m, of)),
                Picked::Gone => {}
                Picked::One(d) => self.act(d, &mut ui),
            }
            ui.out.moving = true;
        }
        if let Some(q) = self.ask_at {
            if i.now >= q {
                self.ask_at = None;
                self.search();
            } else {
                ui.again(q);
            }
        }
        if let Some((path, at)) = self.slow.clone() {
            if i.now >= at {
                self.slow = None;
                if self.t().chosen.len() == 1 && self.t().chosen.contains(&path) {
                    self.start_rename();
                }
            } else {
                ui.again(at);
            }
        }
        let out = ui.finish();
        // What was started meanwhile left its field here.
        let started = std::mem::take(&mut self.mem);
        mem.boxes.extend(started.boxes);
        if started.focus.is_some() {
            mem.focus = started.focus;
        }
        self.mem = mem;
        if self.rename.is_none() && self.mem.focus == Some(id(NAME)) {
            self.mem.focus = None;
        }
        out
    }

    fn keys(&mut self, ui: &mut Ui) {
        let i = ui.i;
        let now = i.now;
        match i.side {
            -1 => self.back(now),
            1 => self.forward(now),
            _ => {}
        }
        let typing = ui.m.focus.is_some();
        for k in i.keys.clone() {
            let (ctrl, shift, alt) = (i.ctrl && !i.alt, i.shift, i.alt && !i.ctrl);
            // These work wherever the keyboard is.
            match k {
                Key::Char('T') if ctrl && shift => {
                    self.reopen_tab(now);
                    ui.m.focus = None;
                    continue;
                }
                Key::Char('T') if ctrl => {
                    self.add_tab(Place::Home, now);
                    ui.m.focus = None;
                    continue;
                }
                Key::Char('W') if ctrl => {
                    self.close_tab(self.on, &mut ui.out.cmds);
                    continue;
                }
                Key::Char('N') if ctrl && !shift && self.wish.is_none() => {
                    self.asks.push(Ask::Window(self.t().place.clone()));
                    continue;
                }
                Key::Tab if ctrl => {
                    let n = self.tabs.len();
                    self.on = (self.on + if shift { n - 1 } else { 1 }) % n;
                    self.active_pane = 0;
                    self.arrive_again();
                    ui.m.focus = None;
                    continue;
                }
                Key::Tab if !ctrl && !typing && self.right.is_some() => {
                    self.switch_pane(if self.active_pane == 0 { 1 } else { 0 });
                    continue;
                }
                Key::Char(c @ '1'..='9') if ctrl && !shift => {
                    let n = c as usize - '1' as usize;
                    if n < self.tabs.len() {
                        self.on = n;
                        self.active_pane = 0;
                        self.arrive_again();
                    }
                    continue;
                }
                Key::Char('F') | Key::Char('E') if ctrl => {
                    ui.m.focus = Some(id(SEARCH));
                    continue;
                }
                Key::F(3) => {
                    self.toggle_split(now);
                    continue;
                }
                Key::Char('L') if ctrl => {
                    self.edit_path(ui);
                    continue;
                }
                Key::Char('D') if alt => {
                    self.edit_path(ui);
                    continue;
                }
                Key::F(5) => {
                    self.act(Do::Refresh, ui);
                    continue;
                }
                Key::Left if alt => {
                    self.back(now);
                    continue;
                }
                Key::Right if alt => {
                    self.forward(now);
                    continue;
                }
                Key::Up if alt => {
                    self.up(now);
                    continue;
                }
                Key::Char('P') if alt => {
                    self.kept.pane ^= true;
                    self.save();
                    continue;
                }
                Key::Char('N') if ctrl && shift && (!typing || (ui.m.focus == Some(id(SAVE_NAME)) && self.rename.is_none())) => {
                    self.act(Do::NewFolder, ui);
                    continue;
                }
                _ => {}
            }
            if typing {
                continue;
            }
            match k {
                Key::Char('A') if ctrl => self.act(Do::All, ui),
                Key::Char('C') if ctrl && shift => self.act(Do::CopyPath, ui),
                Key::Char('C') if ctrl => self.act(Do::Copy, ui),
                Key::Char('X') if ctrl => self.act(Do::Cut, ui),
                Key::Char('V') if ctrl => self.act(Do::Paste, ui),
                Key::Char('Z') if ctrl && shift => self.act(Do::Redo, ui),
                Key::Char('Z') if ctrl => self.act(Do::Undo, ui),
                Key::Char('Y') if ctrl => self.act(Do::Redo, ui),
                Key::Char('N') if ctrl && shift => self.act(Do::NewFolder, ui),
                Key::Char('H') if ctrl => self.act(Do::Hidden, ui),
                Key::F(2) => self.act(Do::Rename, ui),
                Key::F(10) if shift => self.act(Do::More, ui),
                Key::Menu => self.menu_here((ui.size.0 * 0.4, ui.size.1 * 0.35), now),
                Key::Delete => self.act(if shift { Do::Forever } else { Do::Delete }, ui),
                Key::Enter if alt => self.act(Do::Properties, ui),
                Key::Enter => self.act(Do::Open, ui),
                Key::Back => self.back(now),
                Key::Escape => {
                    if !self.t().query.is_empty() {
                        self.clear_search(ui);
                    } else if self.wish.is_some() {
                        ui.out.cmds.push(Cmd::Close);
                    }
                    self.tab().chosen.clear();
                }
                // In the middle of a name it is a letter like any other.
                Key::Space if !i.ctrl && !i.alt && (self.typed.0.is_empty() || now - self.typed.1 > 0.9) => {
                    let chosen: Vec<Entry> = self.t().chosen().into_iter().cloned().collect();
                    let both = chosen.len() == 2 && !chosen[0].dir && !chosen[1].dir;
                    if both && chosen.iter().any(|e| e.online) {
                        self.say = Some((tr("One of them is stored online. Download it first to compare them").into(), now, false));
                    } else if both {
                        self.look_at_diff(&chosen[0].path, &chosen[1].path, now);
                    } else if let Some(e) =
                        self.t().at.and_then(|n| self.t().entry(n)).filter(|e| self.t().chosen.contains(&e.path)).map(|e| e.path.clone()).or_else(|| chosen.first().map(|e| e.path.clone()))
                    {
                        self.look_at(&e, now);
                    }
                }
                Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End | Key::PageUp | Key::PageDown => self.step(k, ui),
                _ => {}
            }
        }
        // Letters jump to what begins with them.
        if now - self.typed.1 > 0.9 {
            self.typed.0.clear();
        }
        if !typing && i.plain() && !(i.text.trim().is_empty() && self.typed.0.is_empty()) && !i.text.is_empty() {
            self.typed.0 += &i.text.to_lowercase();
            self.typed.1 = now;
            let q = self.typed.0.clone();
            let t = self.t();
            let n = t.shown.len();
            let from = t.at.map_or(0, |a| if q.chars().count() == 1 { a + 1 } else { a });
            let one = q.chars().next().unwrap_or(' ');
            let q = if q.chars().all(|c| c == one) { one.to_string() } else { q };
            if let Some(k) = (0..n).map(|k| (from + k) % n).find(|k| t.entry(*k).is_some_and(|e| e.name.to_lowercase().starts_with(&q))) {
                self.pick(k, false, false);
                self.bring(k);
            }
        }
    }
    fn step(&mut self, k: Key, ui: &Ui) {
        let l = self.layout(ui.size);
        let (cols, _, h) = self.grid(l.list);
        let t = self.t();
        let n = t.shown.len() as isize;
        if n == 0 {
            return;
        }
        let page = ((l.list.h / h).floor() as isize - 1).max(1) * cols as isize;
        let at = t.at.map_or(-1, |a| a as isize);
        let to = match k {
            Key::Left => at - 1,
            Key::Right => at + 1,
            Key::Up => at - cols as isize,
            Key::Down if at < 0 => 0,
            Key::Down => at + cols as isize,
            Key::Home => 0,
            Key::End => n - 1,
            Key::PageUp => at - page,
            _ => at + page,
        };
        // A step down from the last full row goes to the last thing, not nowhere.
        let to = if to < 0 && k == Key::Up { at.max(0) } else { to.clamp(0, n - 1) } as usize;
        if ui.i.ctrl {
            self.tab().at = Some(to);
        } else {
            self.pick(to, false, ui.i.shift);
        }
        self.bring(to);
    }
    /// Choose a thing: alone, in addition, or everything from the last one to it.
    fn pick(&mut self, n: usize, add: bool, range: bool) {
        let (add, range) = if self.one() { (false, false) } else { (add, range) };
        let save_mode = self.wish.as_ref().is_some_and(|w| w.mode == WishKind::Save);
        let t = self.tab();
        let Some((path, name, is_dir)) = t.entry(n).map(|e| (e.path.clone(), e.name.clone(), e.dir)) else { return };
        if range {
            let (a, b) = (t.anchor.min(n), t.anchor.max(n));
            let new: HashSet<String> = (a..=b).filter_map(|k| t.entry(k)).map(|e| e.path.clone()).collect();
            t.chosen = if add { t.chosen.union(&new).cloned().collect() } else { new };
        } else {
            if add {
                if !t.chosen.remove(&path) {
                    t.chosen.insert(path);
                }
            } else {
                t.chosen = HashSet::from([path]);
            }
            t.anchor = n;
        }
        t.at = Some(n);
        if save_mode && !is_dir {
            self.save_name = name.clone();
            self.mem.boxes.insert(id(SAVE_NAME), TextBox::new(&name));
        }
    }
    fn edit_path(&mut self, ui: &mut Ui) {
        let current = self.t().place.display_path().unwrap_or_default();
        let mut b = TextBox::new(&current);
        b.select_all();
        ui.m.boxes.insert(id(PATH), b);
        ui.m.focus = Some(id(PATH));
        self.editing = true;
    }
    fn clear_search(&mut self, ui: &mut Ui) {
        ui.m.boxes.insert(id(SEARCH), TextBox::default());
        self.ask_at = None;
        let t = self.tab();
        t.query.clear();
        t.searching = false;
        t.all.clear();
        t.shown.clear();
        t.scroll.jump(0.0);
        self.refresh();
    }
    fn is_online(&self, path: &str) -> bool {
        self.t().all.iter().any(|e| e.online && e.path == path)
    }
    fn fetch(&mut self, path: &str) {
        if self.fetching.insert(path.to_string()) {
            self.asks.push(Ask::Fetch(path.to_string()));
        }
    }
    /// The button that brings a file here, with how much that is.
    fn draw_fetch(&mut self, ui: &mut Ui, key: &str, r: Rect, e: &Entry) {
        if self.fetching.contains(&e.path) {
            ui.say_mid(tr("Downloading…"), r, 12.5, 400, ui.p.dim);
        } else if ui.button(key, r, &trf!("Download {}", bytes(e.size)), false, true) {
            self.fetch(&e.path);
        }
    }
    fn look_at(&mut self, path: &str, now: f64) {
        if self.glance.is_none() {
            self.glance_from = self.t().flow.sign(path);
        }
        self.unglanced = None;
        self.glance = Some((GlanceTarget::Single(path.into()), now));
        self.glance_scroll = Scroll::default();
        (self.film_on, self.film_seek) = (true, None);
        // Looking at it would fetch all of it, so that is left to a button.
        if self.is_online(path) {
            self.pdf_glance = None;
            return;
        }
        let ext = ext_of(name_of(path));
        if ext == "pdf" {
            self.pdf_glance = Some(PdfGlance { path: path.into(), page: 0, total: 0, picture: None, loading: true });
            self.asks.push(Ask::PdfPage { path: path.into(), page: 0 });
        } else {
            self.pdf_glance = None;
            if TEXTS.contains(&ext.as_str()) && !self.texts.contains_key(path) {
                self.asks.push(Ask::Glance(path.into()));
            }
        }
    }
    fn look_at_diff(&mut self, left: &str, right: &str, now: f64) {
        self.pdf_glance = None;
        self.glance = Some((GlanceTarget::Diff { left: left.into(), right: right.into(), lines: None }, now));
        self.glance_scroll = Scroll::default();
        self.asks.push(Ask::Diff(left.into(), right.into()));
    }

    fn draw_tabs(&mut self, ui: &mut Ui, r: Rect) {
        let mut a = ui.frame(rect(0.0, 0.0, ui.size.0, r.bottom()));
        a = rect(r.x, r.y + 7.0, a.right() - r.x - 70.0, 34.0);
        let n = self.tabs.len();
        let w = ((a.w - 40.0) / n as f32 - 4.0).clamp(64.0, 224.0);
        let mut close = None;
        let mut x = a.x;
        for k in 0..n {
            let on = k == self.on;
            let i = nth(id("tab"), self.tabs[k].id as usize);
            let to = ui.go(nth(i, 3), x, 24.0);
            let mut t = rect(to, a.y, w, a.h);
            if let Held::Tab { n, from } = self.held {
                if n == k && (ui.i.mouse.0 - from).abs() > 6.0 {
                    t.x = (to + ui.i.mouse.0 - from).clamp(a.x, a.right() - w);
                }
            }
            x += w + 4.0;
            let shut = rect(t.right() - 30.0, t.cy() - 11.0, 22.0, 22.0);
            let sh = if w > 90.0 || on { ui.hit(nth(i, 1), shut) } else { Hit::default() };
            let h = if sh.over { Hit { over: true, ..Hit::default() } } else { ui.hit(i, t) };
            let name = self.place_name(&self.tabs[k].place);
            ui.part(i, t, Part::Tab(on), || name.clone());
            if w > 90.0 || on {
                ui.part(nth(i, 1), shut, Part::Button, || format!("{} {name}", tr("Close tab")));
            }
            let v = ui.go(
                nth(i, 2),
                if on {
                    1.0
                } else if h.over {
                    0.45
                } else {
                    0.0
                },
                20.0,
            );
            ui.c.fill(t, 12.0, ui.p.raised.alpha(ui.p.raised.a * 0.85 * v));
            if on {
                ui.c.stroke(t, 12.0, 1.0, Color::WHITE.alpha(0.09));
                ui.lit(t, 12.0, 0.7);
            }
            let mut q = t.inset(12.0, 0.0);
            let place = self.tabs[k].place.clone();
            ui.c.icon(self.glyph_of(&place), q.cut_left(16.0), 14.0, if on { ui.p.accent } else { ui.p.dim });
            q.cut_left(8.0);
            q.cut_right(if w > 90.0 || on { 22.0 } else { 0.0 });
            let tab_label = self.place_name(&place);
            ui.say(&tab_label, q, 12.5, if on { 600 } else { 400 }, if on { ui.p.text } else { ui.p.dim });
            if w > 90.0 || on {
                ui.glow(nth(i, 1), shut, 7.0, sh, false);
                ui.c.icon(g::CLOSE, shut, 9.0, if sh.over { ui.p.text } else { ui.p.faint });
            }
            if ui.over(t) && ui.i.press[0] && !sh.over {
                if !on {
                    self.on = k;
                    self.arrive_again();
                    ui.m.focus = None;
                }
                self.held = Held::Tab { n: k, from: ui.i.mouse.0 };
            }
            if sh.click || h.middle {
                close = Some(k);
            }
            if h.right {
                let p = self.tabs[k].place.clone();
                let m = vec![
                    Item::new(g::ADD, tr("New tab"), Do::TabOf(Place::Home)).keys("Ctrl+T"),
                    Item::new(g::COPY, tr("The same again"), Do::TabOf(p)),
                    Item::new(g::CLOSE, tr("Close"), Do::CloseTab(k)).keys("Ctrl+W").apart(),
                    Item::new(g::CLOSE, tr("Close the others"), Do::CloseOthers(k)).when(n > 1),
                    Item::new(g::UNDO, tr("Reopen closed tab"), Do::Reopen).keys("Ctrl+Shift+T").when(!self.closed.is_empty()).apart(),
                    Item::new(if self.kept.reopen { g::CHECK } else { ' ' }, tr("Open with these tabs next time"), Do::KeepTabs),
                ];
                self.menu = Some((Menu::new(ui.i.mouse, m, ui.i.now), "tab".into()));
            }
            ui.tip(i, t, h.over && self.held == Held::No, &self.tabs[k].place.display_path().unwrap_or_default());
        }
        if let Held::Tab { n, from } = self.held {
            let d = ui.i.mouse.0 - from;
            // Half way over a neighbour it changes places with it.
            let to = if d > w * 0.55 && n + 1 < self.tabs.len() {
                n + 1
            } else if d < -w * 0.55 && n > 0 {
                n - 1
            } else {
                n
            };
            if to != n {
                self.tabs.swap(n, to);
                self.on = to;
                self.held = Held::Tab { n: to, from: from + (to as f32 - n as f32) * (w + 4.0) };
            }
            if !ui.i.down[0] {
                self.held = Held::No;
                // Pulled out, it becomes a window.
                let (mx, my) = ui.i.mouse;
                if self.tabs.len() > 1 && (my > r.bottom() + 70.0 || my < -30.0 || mx < -40.0 || mx > ui.size.0 + 40.0) {
                    self.asks.push(Ask::Window(self.tabs[to].place.clone()));
                    close = Some(to);
                }
            }
            ui.out.moving = true;
        }
        let plus = rect(x + 2.0, a.y + 2.0, 30.0, 30.0);
        if ui.icon_button("plus", plus, g::ADD, tr("New tab (Ctrl+T)"), true) {
            self.add_tab(Place::Home, ui.i.now);
        }
        if let Some(k) = close {
            self.close_tab(k, &mut ui.out.cmds);
        }
    }
    fn glyph_of(&self, p: &Place) -> char {
        if let Some(path) = p.path() {
            if let Some(s) = self.spots.iter().find(|s| s.path.eq_ignore_ascii_case(path)) {
                return s.glyph;
            }
            if self.drives.iter().any(|d| d.path.eq_ignore_ascii_case(path)) {
                return g::DRIVE;
            }
        }
        p.glyph()
    }

    fn draw_bar(&mut self, ui: &mut Ui, r: Rect) {
        let mut a = r.inset(0.0, 4.0);
        let now = ui.i.now;
        let (b, f) = (!self.t().back.is_empty(), !self.t().forward.is_empty());
        if ui.icon_button("back", a.cut_left(36.0), g::BACK, tr("Back (Alt+Left)"), b) {
            self.back(now);
        }
        if ui.icon_button("forward", a.cut_left(36.0), g::FORWARD, tr("Forward (Alt+Right)"), f) {
            self.forward(now);
        }
        if ui.icon_button("up", a.cut_left(36.0), g::UP, tr("Up (Alt+Up)"), self.t().place != Place::Home) {
            self.up(now);
        }
        if ui.icon_button("again", a.cut_left(36.0), g::REFRESH, tr("Refresh (F5)"), true) {
            self.act(Do::Refresh, ui);
        }
        a.cut_left(6.0);
        let find = a.cut_right((ui.size.0 * 0.24).clamp(150.0, 290.0));
        a.cut_right(8.0);
        // The path.
        ui.card(a, 12.0);
        let i = id(PATH);
        if self.editing {
            let t = ui.field(i, a.inset(14.0, 0.0), tr("Type a path"), 13.0);
            if t.enter {
                let s = ui.typed(i).trim().trim_matches('"').to_string();
                self.editing = false;
                ui.m.focus = None;
                let dir = self.t().place.path().map(str::to_string);
                match s.to_lowercase().as_str() {
                    "" => {}
                    low if low == "this pc" || low == tr("This PC").to_lowercase() || is_pc(low) => self.go(Place::Pc, now),
                    "cmd" | "powershell" | "pwsh" | "wt" => self.asks.extend(dir.map(|dir| Ask::Terminal { dir, admin: false })),
                    _ if s.starts_with("shell:") || s.contains("://") => self.asks.push(Ask::Foreign(s)),
                    _ => {
                        if let Some((archive, inner)) = pack::split_archive_path(&s) {
                            if self.wish.is_some() {
                                if let Some(up) = parent_of(&archive) {
                                    self.go(Place::Folder(up), now);
                                    self.tab().want = vec![archive];
                                } else {
                                    self.say = Some((tr("Archives cannot be opened in a file picker").into(), now, true));
                                }
                            } else {
                                self.go(Place::archive(archive, inner), now);
                            }
                        } else {
                            self.go(Place::Folder(if s.ends_with(':') { s + "\\" } else { s }), now);
                        }
                    }
                }
            } else if t.escape || ui.m.focus != Some(i) {
                self.editing = false;
                if ui.m.focus == Some(i) {
                    ui.m.focus = None;
                }
            }
        } else {
            self.draw_crumbs(ui, a);
        }
        // The search.
        ui.card(find, 12.0);
        let i = id(SEARCH);
        let mut q = find.inset(12.0, 0.0);
        ui.c.icon(g::SEARCH, q.cut_left(16.0), 13.5, ui.p.dim);
        q.cut_left(8.0);
        if !ui.typed(i).is_empty() {
            let x = q.cut_right(24.0).center(22.0, 22.0);
            if ui.icon_button("unfind", x, g::CLOSE, "", true) {
                self.clear_search(ui);
            }
        }
        let hint = trf!("Search {}", self.place_name(&self.t().place));
        let t = ui.field(i, q, &hint, 13.0);
        if t.escape {
            self.clear_search(ui);
            ui.m.focus = None;
        }
        if t.changed {
            let s = ui.typed(i).trim().to_string();
            if s.is_empty() {
                self.clear_search(ui);
            } else {
                self.tab().query = s;
                if self.t().place == Place::Bin || self.t().place.is_smart() {
                    self.arrange();
                } else {
                    self.ask_at = Some(now + 0.22);
                }
            }
        }
        if t.enter {
            ui.m.focus = None;
            if self.ask_at.take().is_some() {
                self.search();
            }
            if !self.t().shown.is_empty() {
                self.pick(0, false, false);
            }
        }
    }
    fn draw_crumbs(&mut self, ui: &mut Ui, mut a: Rect) {
        let place = self.t().place.clone();
        // Crisp Git branch chip on the right edge of the breadcrumb bar inside Git repositories.
        let mut git_hit = false;
        if let Place::Folder(ref dir) = place {
            if let Some(git) = self.git_info.get(&dir.to_lowercase()).and_then(|o| o.as_ref()).cloned() {
                if a.w > 220.0 {
                    let chip_txt = if git.dirty_count > 0 { format!("{} · {}", git.branch, git.dirty_count) } else { git.branch.clone() };
                    let chip_w = (ui.width(&chip_txt, 11.5, 600) + 28.0).clamp(54.0, a.w * 0.36);
                    let chip_slot = a.cut_right(chip_w + 6.0);
                    let chip_r = rect(chip_slot.x + 2.0, chip_slot.y + 6.0, chip_slot.w - 8.0, chip_slot.h - 12.0);
                    let gid = id("git_chip");
                    let gh = ui.hit(gid, chip_r);
                    ui.part(gid, chip_r, Part::Button, || trf!("Git, {}", chip_txt));
                    git_hit = gh.over;
                    let tone = if git.dirty_count > 0 { ui.p.warn } else { ui.p.accent };
                    ui.c.fill(chip_r, 8.0, tone.alpha(if gh.over { 0.24 } else { 0.16 }));
                    ui.c.stroke(chip_r, 8.0, 1.0, tone.alpha(0.42));
                    ui.c.circle(chip_r.x + 10.0, chip_r.cy(), 3.2, if git.dirty_count > 0 { ui.p.warn } else { ui.p.good });
                    ui.say(&chip_txt, rect(chip_r.x + 18.0, chip_r.y, (chip_r.w - 22.0).max(10.0), chip_r.h), 11.5, 600, ui.p.text);
                    let tip = if git.dirty_count > 0 {
                        trf!("Git: {} ({} modified/untracked) — {}", git.branch, git.dirty_count, git.root.display())
                    } else {
                        trf!("Git: {} (clean) — {}", git.branch, git.root.display())
                    };
                    ui.tip(gid, chip_r, gh.over, &tip);
                }
            }
        }
        let mut v: Vec<(String, Place)> = match &place {
            Place::Folder(p) => words::crumbs(p).into_iter().map(|(n, p)| (n, Place::Folder(p))).collect(),
            Place::Archive { archive, inner } => {
                let mut parts: Vec<(String, Place)> = parent_of(archive).map(|p| words::crumbs(&p).into_iter().map(|(n, p)| (n, Place::Folder(p))).collect()).unwrap_or_default();
                parts.push((name_of(archive).into(), Place::archive(archive.clone(), "")));
                if !inner.is_empty() {
                    let mut acc = String::new();
                    for seg in inner.split('/').filter(|s| !s.is_empty()) {
                        acc = if acc.is_empty() { seg.to_string() } else { format!("{acc}/{seg}") };
                        parts.push((seg.to_string(), Place::archive(archive.clone(), acc.clone())));
                    }
                }
                parts
            }
            Place::Smart(q) => vec![(smart_label(q, Some(&self.kept.tags)), place.clone())],
            p => vec![(p.name(), p.clone())],
        };
        let disk_prefix = match &place {
            Place::Folder(p) => Some(p.as_str()),
            Place::Archive { archive, .. } => Some(archive.as_str()),
            _ => None,
        };
        if let Some(p) = disk_prefix {
            if let Some(d) = self.drives.iter().find(|d| p.to_lowercase().starts_with(&d.path.to_lowercase())) {
                if let Some(f) = v.first_mut() {
                    f.0 = d.name.clone();
                }
            }
            v.insert(0, (String::new(), Place::Pc));
        }
        ui.clip(a);
        let widths: Vec<f32> = v.iter().map(|(n, _)| if n.is_empty() { 30.0 } else { ui.width(n, 13.0, 500) + 16.0 }).collect();
        // Too long: what is in the middle gives way.
        let mut from = 1;
        while v.len() > 3 && from < v.len() - 2 && widths[0] + widths[from..].iter().sum::<f32>() + (v.len() - from) as f32 * 16.0 > a.w - 20.0 {
            from += 1;
        }
        let mut x = a.x + 7.0;
        let mut to = None;
        let last = v.len() - 1;
        let busy = ui.over(a);
        let mut on_one = false;
        for (n, (name, p)) in v.iter().enumerate() {
            if n > 0 && n < from {
                continue;
            }
            if n > 0 {
                ui.c.icon(g::RIGHT, rect(x, a.y, 14.0, a.h), 8.5, ui.p.faint);
                x += 15.0;
            }
            let r = rect(x, a.y + 4.0, widths[n], a.h - 8.0);
            let i = nth(id("crumb"), n);
            let h = ui.hit(i, r);
            let said = self.place_name(p);
            ui.part(i, r, Part::Button, || said);
            on_one |= h.over;
            ui.glow(i, r, 8.0, h, false);
            let over = p.drop_target().is_some_and(|t| self.over.as_deref() == Some(t.as_str()));
            if over {
                ui.c.fill(r, 8.0, ui.p.accent.alpha(0.3));
            }
            if name.is_empty() {
                ui.c.icon(g::PC, r, 14.0, ui.p.dim);
            } else {
                ui.say_mid(name, r, 13.0, if n == last { 600 } else { 500 }, if n == last { ui.p.text } else { ui.p.dim });
            }
            if h.click {
                to = Some((p.clone(), false));
            }
            if h.middle {
                to = Some((p.clone(), true));
            }
            x += widths[n];
        }
        ui.unclip();
        if busy && !on_one && !git_hit {
            ui.out.solid.push(a);
            if ui.i.press[0] {
                self.edit_path(ui);
            }
        }
        match to {
            Some((p, true)) => self.add_tab(p, ui.i.now),
            Some((p, _)) if p != place => {
                let from = place.path().map(str::to_string);
                let arch_file = place.archive_parts().map(|(a, _)| a.to_string());
                self.go(p.clone(), ui.i.now);
                self.tab().side = -1.0;
                // The part of the way that was left is what is chosen.
                if let (Some(f), Some(p)) = (from.or(arch_file), p.path()) {
                    let next = words::crumbs(&f).into_iter().map(|c| c.1).find(|c| parent_of(c).as_deref() == Some(p));
                    self.tab().want.extend(next);
                }
            }
            _ => {}
        }
    }

    fn drag_side(&mut self, ui: &mut Ui, side: Rect) {
        let grip = rect(side.right() + 1.0, side.y, 7.0, side.h);
        if ui.over(grip) && self.held == Held::No {
            ui.out.cursor = Cursor::Sideways;
            if ui.i.press[0] {
                self.held = Held::Side { from: ui.i.mouse.0, was: self.kept.side };
            }
        }
        if let Held::Side { from, was } = self.held {
            ui.out.cursor = Cursor::Sideways;
            self.kept.side = (was + ui.i.mouse.0 - from).clamp(150.0, 360.0);
            if !ui.i.down[0] {
                self.held = Held::No;
                self.save();
            }
            ui.out.moving = true;
        }
    }
    fn draw_side(&mut self, ui: &mut Ui, side: Rect) {
        if side.w <= 0.0 {
            return;
        }
        let rows = self.side_rows(side);
        let total = rows.last().map_or(0.0, |r| r.0.bottom() - side.y) + 6.0;
        ui.clip(side);
        let place = self.t().place.clone();
        let mut act = None;
        for (n, (r, p, row)) in rows.iter().enumerate() {
            let r = r.offset(0.0, -self.side_scroll.at);
            if r.bottom() < side.y || r.y > side.bottom() {
                continue;
            }
            let i = nth(id("side"), n);
            if let SideRow::Head(s) = row {
                ui.say(s, rect(r.x + 12.0, r.y + 4.0, r.w - 20.0, r.h - 4.0), 11.5, 600, ui.p.faint);
                continue;
            }
            if let SideRow::Section(s, kind, open) = *row {
                let b = rect(r.x + 2.0, r.y + 2.0, r.w - 10.0, r.h - 2.0);
                let h = ui.hit(i, b);
                ui.glow(i, b, 8.0, h, false);
                ui.part(i, b, Part::Toggle(open), || s.into());
                ui.c.icon(if open { g::DOWN } else { g::RIGHT }, rect(b.x + 8.0, b.y, 12.0, b.h), 8.5, ui.p.faint);
                ui.say(s, rect(b.x + 24.0, b.y, b.w - 28.0, b.h), 11.5, 600, if h.over { ui.p.dim } else { ui.p.faint });
                if h.click {
                    match kind {
                        SectionKind::Smart => self.smart_open = !self.smart_open,
                        SectionKind::Tags => self.tags_open = !self.tags_open,
                    }
                }
                continue;
            }
            let b = rect(r.x + 1.0, r.y + 1.0, r.w - 9.0, r.h - 2.0);
            let h = ui.hit(i, b);
            let on = *p == place && !matches!(row, SideRow::Drive(k) if self.drives[*k].foreign);
            let name = match row {
                SideRow::Drive(k) => format!("{}, {}", self.drives[*k].name, tr("{} free").replace("{}", &bytes(self.drives[*k].free))),
                SideRow::Tag(k) => self.kept.tags.defs[*k].name.clone(),
                SideRow::Item(s, _) => s.clone(),
                _ => self.place_name(p),
            };
            ui.part(i, b, Part::Tab(on), || name);
            ui.glow(i, b, 10.0, h, on);
            let mark = ui.go(nth(i, 9), on as u8 as f32, 18.0);
            if mark > 0.01 {
                ui.c.fill(rect(b.x + 3.0, b.cy() - 8.0 * mark, 3.0, 16.0 * mark), 1.5, ui.p.accent.alpha(mark));
            }
            if p.path().is_some_and(|p| self.over.as_deref() == Some(p)) {
                ui.c.fill(b, 10.0, ui.p.accent.alpha(0.28));
                ui.c.stroke(b, 10.0, 1.5, ui.p.accent);
            }
            let mut q = b.inset(13.0, 0.0);
            match row {
                SideRow::Item(name, gl) => {
                    ui.c.icon(*gl, q.cut_left(17.0), 15.0, if on { ui.p.accent } else { ui.p.dim });
                    q.cut_left(10.0);
                    ui.say(name, q, 13.0, if on { 600 } else { 400 }, ui.p.text);
                }
                SideRow::Tag(idx) => {
                    if let Some(def) = self.kept.tags.defs.get(*idx) {
                        let dot_col = Color::parse(&def.color_hex).unwrap_or(ui.p.accent);
                        let dot_slot = q.cut_left(17.0);
                        ui.c.circle(dot_slot.cx(), dot_slot.cy(), 4.8, dot_col);
                        q.cut_left(9.0);
                        let count = self.kept.tags.paths_with_tag(&def.id).len();
                        if count > 0 {
                            ui.say_right(&count.to_string(), q.cut_right(26.0), 11.0, 500, ui.p.faint);
                        }
                        ui.say(&def.name, q, 12.5, if on { 600 } else { 400 }, ui.p.text);
                    }
                }
                SideRow::Drive(k) => {
                    let d = &self.drives[*k];
                    ui.c.icon(
                        if d.foreign {
                            g::PHONE
                        } else if d.removable {
                            g::USB
                        } else {
                            g::DRIVE
                        },
                        q.cut_left(17.0),
                        15.0,
                        if on { ui.p.accent } else { ui.p.dim },
                    );
                    q.cut_left(10.0);
                    if d.total > 0 {
                        let mut line = q.cut_bottom(14.0);
                        line = rect(line.x, line.y + 2.0, line.w, 4.0);
                        let used = 1.0 - d.free as f32 / d.total as f32;
                        let u = ui.go(nth(i, 8), used, 6.0);
                        ui.c.fill(line, 2.0, ui.p.track);
                        ui.c.fill(rect(line.x, line.y, (line.w * u).max(4.0), 4.0), 2.0, if used > 0.92 { ui.p.bad } else { ui.p.accent.alpha(0.85) });
                        q.y += 2.0;
                    }
                    ui.say(&d.name, q, 13.0, if on { 600 } else { 400 }, ui.p.text);
                    if d.total > 0 {
                        ui.tip(i, b, h.over, &trf!("{} free of {}", bytes(d.free), bytes(d.total)));
                    }
                }
                SideRow::Head(_) | SideRow::Section(..) => {}
            }
            if h.click {
                act = Some(match row {
                    SideRow::Drive(k) if self.drives[*k].foreign => {
                        self.asks.push(Ask::Foreign(self.drives[*k].path.clone()));
                        continue;
                    }
                    _ => Do::Go(p.clone()),
                });
            }
            if h.middle {
                act = Some(Do::TabOf(p.clone()));
            }
            if let (true, SideRow::Drive(k), false) = (h.right, row, *p == Place::Pc) {
                self.menu_drive(*k, ui);
            } else if h.right {
                let mut m = vec![Item::new(g::FOLDER, tr("Open"), Do::Go(p.clone())), Item::new(g::ADD, tr("Open in a new tab"), Do::TabOf(p.clone()))];
                if let Some(path) = p.path() {
                    if self.kept.pins.iter().any(|x| x == path) {
                        m.push(Item::new(g::UNPIN, tr("Unpin from the sidebar"), Do::Unpin(path.into())).apart());
                    }
                }
                if *p == Place::Bin {
                    m.push(Item::new(g::DELETE, tr("Empty the Recycle Bin"), Do::EmptyBin).alarm().apart());
                }
                self.menu = Some((Menu::new(ui.i.mouse, m, ui.i.now), "side".into()));
            }
        }
        let mut s = self.side_scroll;
        s.run(ui, "sides", side, total);
        self.side_scroll = s;
        ui.unclip();
        if let Some(d) = act {
            self.act(d, ui);
        }
    }

    fn draw_tools(&mut self, ui: &mut Ui, r: Rect) {
        let bin = self.t().place == Place::Bin;
        let in_archive = self.t().place.is_archive();
        let dir = self.t().place.path().is_some();
        let some = !self.t().chosen.is_empty();
        let picker = self.wish.is_some();
        let mut x = r.x + 8.0;
        let y = r.y + 7.0;
        let mut act = None;
        if bin {
            if !picker {
                let (w, c) = ui.chip("restore", x, y, Some(g::UNDO), if some { tr("Restore") } else { tr("Restore all") }, false, false);
                if c && !self.t().all.is_empty() {
                    if !some {
                        self.act(Do::All, ui);
                    }
                    act = Some(Do::Restore);
                }
                x += w + 4.0;
                let (_, c) = ui.chip("empty", x, y, Some(g::DELETE), tr("Empty the bin"), false, false);
                if c {
                    act = Some(Do::EmptyBin);
                }
            }
        } else if in_archive {
            let writable_arch = self.t().place.is_writable_archive();
            let (w, c) = ui.chip("extract_all", x, y, Some(g::ZIP), tr("Extract all"), false, true);
            if c && !picker {
                act = Some(Do::ArchiveExtractAll);
            }
            x += w + 6.0;
            if some {
                let (w, c) = ui.chip("extract_sel", x, y, Some(g::ZIP), tr("Extract selected"), false, false);
                if c && !picker {
                    act = Some(Do::ArchiveExtractSelected);
                }
                x += w + 6.0;
            }
            for (name, gl, tip, d, on) in [
                ("arch_mkdir", g::NEW_FOLDER, tr("New folder (Ctrl+Shift+N)"), Do::NewFolder, !picker && writable_arch),
                ("arch_paste", g::PASTE, tr("Add copied files (Ctrl+V)"), Do::Paste, self.can_paste && !picker && writable_arch),
                ("arch_rename", g::RENAME, tr("Rename (F2)"), Do::Rename, some && !picker && writable_arch),
                ("arch_del", g::DELETE, tr("Delete from archive (Del)"), Do::Delete, some && !picker && writable_arch),
            ] {
                if ui.icon_button(name, rect(x, y, 34.0, 32.0), gl, tip, on) {
                    act = Some(d);
                }
                x += 35.0;
            }
            if self.right.is_some() && some && !picker && self.other_dir().is_some() {
                if ui.icon_button("extract_other", rect(x, y, 34.0, 32.0), g::RIGHT, tr("Extract to other pane"), true) {
                    act = Some(Do::CopyToOther);
                }
                x += 35.0;
            }
            if !writable_arch {
                let ro_w = ui.width(tr("Read-only"), 11.5, 600) + 18.0;
                let ro_r = rect(x + 4.0, y + 4.0, ro_w, 24.0);
                ui.c.fill(ro_r, 8.0, ui.p.well);
                ui.c.stroke(ro_r, 8.0, 1.0, ui.p.line);
                ui.say_mid(tr("Read-only"), ro_r, 11.5, 600, ui.p.dim);
                x += ro_w + 8.0;
            }
        } else {
            if picker {
                if ui.button("new_folder", rect(x, y, 104.0, 32.0), tr("New folder"), false, dir) {
                    act = Some(Do::NewFolder);
                }
                x += 110.0;
            } else {
                let (w, c) = ui.chip("new", x, y, Some(g::ADD), tr("New"), true, false);
                if c {
                    let m = vec![
                        Item::new(g::NEW_FOLDER, tr("Folder"), Do::NewFolder).keys("Ctrl+Shift+N").when(dir),
                        Item::new(g::FILE, tr("Text file"), Do::NewFile("New text file.txt")).when(dir),
                        Item::new(g::FILE, tr("Markdown file"), Do::NewFile("New note.md")).when(dir),
                    ];
                    self.menu = Some((Menu::new((x, y + 36.0), m, ui.i.now), "new".into()));
                }
                x += w + 6.0;
            }
            for (name, gl, tip, d, on) in [
                ("cut", g::CUT, tr("Cut (Ctrl+X)"), Do::Cut, some && !picker),
                ("copy", g::COPY, tr("Copy (Ctrl+C)"), Do::Copy, some),
                ("paste", g::PASTE, tr("Paste (Ctrl+V)"), Do::Paste, self.can_paste && dir && !picker),
                ("name", g::RENAME, tr("Rename (F2)"), Do::Rename, some && !picker),
                ("del", g::DELETE, tr("Delete (Del)"), Do::Delete, some && !picker),
            ] {
                if ui.icon_button(name, rect(x, y, 34.0, 32.0), gl, tip, on) {
                    act = Some(d);
                }
                x += 35.0;
            }
            if self.right.is_some() && some && !picker && (self.other_dir().is_some() || self.other_writable_archive().is_some()) {
                let tip = if self.other_writable_archive().is_some() { tr("Add to archive in other pane") } else { tr("Copy to other pane") };
                if ui.icon_button("copy_other", rect(x, y, 34.0, 32.0), g::RIGHT, tip, true) {
                    act = Some(Do::CopyToOther);
                }
                x += 35.0;
                if self.other_dir().is_some() {
                    if ui.icon_button("move_other", rect(x, y, 34.0, 32.0), g::FORWARD, tr("Move to other pane"), true) {
                        act = Some(Do::MoveToOther);
                    }
                    x += 35.0;
                }
            }
        }
        let v = self.t().view;
        let mut q = rect(r.x, y, r.w - 8.0, 32.0);
        if ui.icon_button("pane", q.cut_right(34.0), g::PANE, tr("Details (Alt+P)"), ui.size.0 > 860.0) {
            self.kept.pane ^= true;
            self.save();
        }
        if !picker && ui.icon_button("split", q.cut_right(34.0), g::WINDOW, tr("Split view (F3)"), ui.size.0 > 520.0) {
            act = Some(Do::ToggleSplit);
        }
        if let Some(d_path) = self.t().place.path().map(str::to_string) {
            if ui.icon_button("sizes", q.cut_right(34.0), g::SPEED, tr("Scan folder sizes"), true) {
                act = Some(Do::FolderSizes(d_path));
            }
            if !picker && ui.icon_button("dups", q.cut_right(34.0), g::COPY, tr("Find duplicate files"), true) {
                act = Some(Do::FindDuplicates);
            }
        }
        if q.right() - 210.0 > x {
            let lw = 43.0 + ui.width(tr("View"), 12.5, 500) + 17.0;
            let at = q.right() - lw;
            let (_, c) = ui.chip(
                "view",
                at,
                y,
                Some(match v.look {
                    Look::Details => g::LIST,
                    _ => g::GRID,
                }),
                tr("View"),
                true,
                false,
            );
            if c {
                let on = |l: Look, s: f32| v.look == l && (l != Look::Icons || v.icon == s);
                let mut m = vec![];
                for (gl, name, look, s, k) in [
                    (g::GRID, tr("Extra large icons"), Look::Icons, 224.0, "Ctrl+Shift+1"),
                    (g::GRID, tr("Large icons"), Look::Icons, 144.0, ""),
                    (g::GRID, tr("Medium icons"), Look::Icons, 96.0, ""),
                    (g::GRID, tr("Small icons"), Look::Icons, 56.0, ""),
                    (g::LIST, tr("Tiles"), Look::Tiles, 0.0, ""),
                    (g::LIST, tr("Details"), Look::Details, 0.0, "Ctrl+Shift+6"),
                ] {
                    let _ = k;
                    m.push(Item::new(if on(look, s) { g::CHECK } else { gl }, name, Do::Look(look, s)));
                }
                m.push(Item::new(if self.kept.hidden { g::CHECK } else { g::EYE }, tr("Hidden files"), Do::Hidden).keys("Ctrl+H").apart());
                m.push(Item::new(if self.kept.own_icons { g::CHECK } else { g::FILE }, tr("Sheen's file icons"), Do::OwnIcons));
                self.menu = Some((Menu::new((at, y + 36.0), m, ui.i.now), "view".into()));
            }
            let sw = 43.0 + ui.width(tr("Sort"), 12.5, 500) + 17.0;
            let at = at - sw - 2.0;
            let (_, c) = ui.chip("sort", at, y, Some(g::SORT), tr("Sort"), true, false);
            if c {
                let mut m: Vec<Item<Do>> = [(tr("Name"), By::Name), (tr("Date modified"), By::Date), (tr("Type"), By::Kind), (tr("Size"), By::Size)]
                    .into_iter()
                    .map(|(n, b)| Item::new(if v.by == b { g::CHECK } else { ' ' }, n, Do::By(b)))
                    .collect();
                m.push(Item::new(if v.down { g::UPWARD } else { g::DOWN }, if v.down { tr("Ascending") } else { tr("Descending") }, Do::Turn).apart());
                self.menu = Some((Menu::new((at, y + 36.0), m, ui.i.now), "sort".into()));
            }
        }
        if let Some(d) = act {
            self.act(d, ui);
        }
    }

    fn picture(&mut self, e: &Entry, size: f32) -> Option<Arc<Picture>> {
        let ext = ext_of(&e.name);
        let px = match size * self.scale {
            s if s <= 32.0 => 32,
            s if s <= 64.0 => 64,
            s if s <= 128.0 => 128,
            s if s <= 256.0 => 256,
            _ => 1024,
        };
        let in_archive = pack::parse_entry_path(&e.path).is_some();
        let use_real = if in_archive { size > 64.0 && PICTURES.contains(&ext.as_str()) } else { SEEN.contains(&ext.as_str()) };
        let of = if use_real { e.path.clone() } else { format!("*.{ext}") };
        self.ask_picture(Pic { of, px: if use_real { px } else { px.min(256) } })
    }
    fn ask_picture(&mut self, k: Pic) -> Option<Arc<Picture>> {
        if let Some((Some(p), _)) = self.pics.get(&k) {
            if let Some(pos) = self.pic_use.iter().position(|x| x == &k) {
                self.pic_use.remove(pos);
                self.pic_use.push_back(k);
            }
            return Some(p.clone());
        }
        if !self.pics.contains_key(&k) {
            while self.pics.len() >= MAX_PICS {
                if let Some(old) = self.pic_use.pop_front() {
                    self.pics.remove(&old);
                } else {
                    break;
                }
            }
            self.pic_use.push_back(k.clone());
            self.pics.insert(k.clone(), (None, false));
            self.asks.push(Ask::Picture(k.clone()));
        }
        // Another size is better than none.
        [256, 128, 64, 32, 1024].into_iter().filter(|px| *px != k.px).find_map(|px| self.pics.get(&Pic { of: k.of.clone(), px })?.0.clone())
    }
    /// What can be played, and is here.
    fn plays(&self, e: &Entry) -> bool {
        let x = ext_of(&e.name);
        !e.dir && !e.online && (is_film(&x) || is_sound(&x)) && pack::parse_entry_path(&e.path).is_none() && self.t().place != Place::Bin
    }
    /// Asked for only when it is about to be seen.
    fn film_of(&mut self, e: &Entry) -> Option<Film> {
        if !self.plays(e) {
            return None;
        }
        if let Some(f) = self.films.get(&e.path) {
            return *f;
        }
        self.films.insert(e.path.clone(), None);
        self.asks.push(Ask::Film(e.path.clone()));
        None
    }
    /// How long a film is, in its corner. The pointer goes through it from left to right.
    fn draw_skim(&mut self, ui: &mut Ui, e: &Entry, r: Rect) {
        if !is_film(&ext_of(&e.name)) || r.w < 60.0 || !self.plays(e) {
            return;
        }
        let secs = self.film_of(e).map_or(0.0, |f| f.secs);
        let mut at = None;
        if ui.over(r) && !ui.i.down[0] && matches!(self.held, Held::No) {
            let now = ui.i.now;
            if self.on_film.as_ref().is_none_or(|f| f.0 != e.path) {
                self.on_film = Some((e.path.clone(), now));
            }
            let since = self.on_film.as_ref().map_or(now, |f| f.1);
            // Not for a pointer that only passes by.
            if now - since < 0.12 {
                ui.again(since + 0.12);
            } else {
                let k = ((ui.i.mouse.0 - r.x) / r.w).clamp(0.0, 0.999);
                let n = (k * films::PICTURES as f32) as usize;
                if !self.skims.iter().any(|s| s.path == e.path) {
                    if self.skims.len() >= 3 {
                        self.skims.remove(0);
                    }
                    self.skims.push(Skim::new(&e.path, now));
                    self.asks.push(Ask::Frames { path: e.path.clone(), first: n });
                }
                let s = self.skims.iter_mut().find(|s| s.path == e.path);
                if let Some(p) = s.and_then(|s| {
                    s.last = now;
                    s.near(n)
                }) {
                    let q = (r.w * 0.07).clamp(2.0, 10.0);
                    ui.c.picture(p, r, q, 1.0, true);
                    ui.clip(r);
                    ui.c.fill(rect(r.x, r.bottom() - 3.0, r.w, 3.0), 0.0, Color::BLACK.alpha(0.45));
                    ui.c.fill(rect(r.x, r.bottom() - 3.0, r.w * k, 3.0), 0.0, ui.p.accent);
                    ui.unclip();
                    at = Some(k as f64 * secs);
                }
            }
        } else if self.on_film.as_ref().is_some_and(|f| f.0 == e.path) {
            self.on_film = None;
        }
        if secs > 0.0 {
            let s = films::clock(at.unwrap_or(secs));
            let w = ui.width(&s, 10.5, 600) + 10.0;
            let gap = if r.h < 70.0 { 3.0 } else { 6.0 };
            let b = rect(r.right() - w - gap, r.bottom() - 16.0 - gap, w, 16.0);
            ui.c.fill(b, 5.0, Color::BLACK.alpha(0.66));
            ui.say_mid(&s, b, 10.5, 600, Color::WHITE);
        }
    }
    /// The sign of a thing: a folder of ours, or the picture Windows has for it. Returns where it is.
    fn draw_sign(&mut self, ui: &mut Ui, e: &Entry, r: Rect, k: f32) -> Rect {
        if e.dir {
            let gl = self.spots.iter().find(|s| s.path.eq_ignore_ascii_case(&e.path)).map(|s| s.glyph);
            folder(ui, r, gl, k);
            return r;
        }
        let ext = ext_of(&e.name);
        let real = PICTURES.contains(&ext.as_str());
        let own = if self.kept.own_icons { signs::kind_of(&ext) } else { None };
        if let Some(kind) = own {
            // What is in a file says more than its kind, as soon as it is large enough to be seen.
            let inside = SEEN.contains(&ext.as_str()) && (r.w > 30.0 || kind == signs::Kind::Picture);
            let there = if inside { self.picture(e, r.w) } else { None };
            // For some, Windows only has the icon of the app, which is no picture of anything.
            if there.is_none_or(|p| kind != signs::Kind::Picture && p.w == p.h) {
                signs::sheet(ui, r, kind, &ext, k);
                // The cloud of a file that is not here has that corner.
                if r.w >= 40.0 && !e.online {
                    let at = signs::mark(r);
                    if let Some(p) = self.ask_picture(Pic { of: format!("app:{ext}"), px: if at.w * self.scale <= 32.0 { 32 } else { 64 } }) {
                        ui.c.picture(&p, at, 0.0, k, true);
                    }
                }
                return r;
            }
        }
        match self.picture(e, r.w) {
            Some(p) => {
                let fit = {
                    let s = (r.w / p.w as f32).min(r.h / p.h as f32).min(if real { 1e3 } else { r.w / p.w.max(p.h) as f32 });
                    r.center(p.w as f32 * s, p.h as f32 * s)
                };
                let q = if real { (r.w * 0.07).clamp(2.0, 10.0) } else { 0.0 };
                ui.c.picture(&p, fit, q, k, true);
                if real && r.w > 40.0 {
                    ui.c.stroke(fit, q, 1.0, Color::WHITE.alpha(0.12 * k));
                }
                fit
            }
            None => {
                page(ui, r, &ext, k);
                r
            }
        }
    }

    fn split_sizes_rect(&self, list: Rect, t: &Tab) -> (Rect, Option<Rect>) {
        if let Some(dir) = t.place.path() {
            if (self.show_sizes.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(dir)) || self.size_scanning.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(dir))) && list.h > 250.0 {
                let mut rem = list;
                let panel_h = if self.sizes_treemap { (list.h * 0.44).clamp(160.0, 270.0) } else { (list.h * 0.36).clamp(130.0, 210.0) };
                let panel = rem.cut_bottom(panel_h);
                rem.cut_bottom(6.0);
                return (rem, Some(panel));
            }
        }
        (list, None)
    }
    fn draw_pane_slot(&mut self, ui: &mut Ui, l: &Layout, pane: u8) {
        let (box_r, head_r, list_r) = if pane == 0 { (l.left_box, l.left_head, l.left_list) } else { (l.right_box, l.right_head, l.right_list) };
        let prev = self.active_pane;
        self.active_pane = pane;
        let active = prev == pane;
        let hdr = rect(box_r.x + 8.0, box_r.y + 4.0, (box_r.w - 16.0).max(20.0), 22.0);
        ui.c.fill(hdr, 7.0, if active { ui.p.accent.alpha(0.16) } else { ui.p.well });
        if active {
            ui.c.stroke(hdr, 7.0, 1.0, ui.p.accent.alpha(0.45));
        }
        let label = self.t().place.display_path().unwrap_or_else(|| self.t().place.name());
        ui.say(&label, hdr.inset(10.0, 0.0), 11.5, if active { 600 } else { 400 }, if active { ui.p.text } else { ui.p.dim });
        let (list_adj, sizes_r) = self.split_sizes_rect(list_r, self.t());
        let l_slot = Layout { head: head_r, list: list_adj, ..*l };
        match (&self.t().place, self.t().query.is_empty()) {
            (Place::Home, true) => self.draw_home(ui, list_adj),
            (Place::Pc, true) => self.draw_pc(ui, list_adj),
            _ => self.draw_list_in(ui, &l_slot, pane, active),
        }
        if let Some(sr) = sizes_r {
            self.draw_folder_sizes(ui, sr);
        }
        self.active_pane = prev;
    }
    fn draw_list_in(&mut self, ui: &mut Ui, l: &Layout, pane: u8, active: bool) {
        let mut list = l.list;
        let n = self.t().shown.len();
        if let Some(note) = self.t().encrypted_note.clone() {
            if n > 0 && list.h > 80.0 {
                let banner = list.cut_top(36.0).inset(10.0, 3.0);
                ui.c.fill(banner, 9.0, ui.p.warn.alpha(0.16));
                ui.c.stroke(banner, 9.0, 1.0, ui.p.warn.alpha(0.45));
                let mut bq = banner.inset(10.0, 0.0);
                ui.c.icon(g::SHIELD, bq.cut_left(18.0), 14.0, ui.p.warn);
                bq.cut_left(8.0);
                if ui.icon_button("enc_dismiss", bq.cut_right(24.0).center(22.0, 22.0), g::CLOSE, tr("Dismiss"), true) {
                    self.tab().encrypted_note = None;
                }
                ui.say(&note, bq, 12.0, 500, ui.p.text);
            }
        }
        if active {
            if let Some(k) = self.bring.take() {
                let c = self.cell(list, k);
                let y = c.y - list.y + self.t().scroll.at;
                self.tab().scroll.show(y - 6.0, c.h + 12.0, list.h);
            }
        }
        if l.head.h > 0.0 {
            self.draw_head(ui, l.head);
        }
        let (cols, _, h) = self.grid(list);
        let total = (n.div_ceil(cols)) as f32 * h + 16.0;
        if active && ui.over(list) && ui.i.ctrl && ui.i.wheel != 0.0 {
            let (v, up) = (self.t().view, ui.i.wheel > 0.0);
            const STEPS: [f32; 6] = [56.0, 76.0, 96.0, 144.0, 192.0, 256.0];
            self.set_view(|v| match (v.look, up) {
                (Look::Details, true) => v.look = Look::Tiles,
                (Look::Tiles, true) => (v.look, v.icon) = (Look::Icons, 56.0),
                (Look::Tiles, false) => v.look = Look::Details,
                (Look::Icons, true) => v.icon = STEPS.into_iter().find(|s| *s > v.icon).unwrap_or(256.0),
                (Look::Icons, false) => match STEPS.into_iter().rev().find(|s| *s < v.icon) {
                    Some(s) => v.icon = s,
                    None => v.look = Look::Tiles,
                },
                _ => {}
            });
            if v != self.t().view {
                self.tab().came = ui.i.now - 0.1;
            }
        }
        let t = ui.since(self.t().came, 0.26);
        let dx = (1.0 - t) * 22.0 * self.t().side;
        ui.clip(rect(list.x + 1.0, list.y, list.w - 2.0, list.h - 1.0));
        ui.c.layer(t);
        let first = ((self.t().scroll.at / h).floor().max(0.0) as usize) * cols;
        let last = (((self.t().scroll.at + list.h) / h).ceil() as usize + 1) * cols;
        let mut hits = vec![];
        let seen: Vec<(usize, Entry)> = (first..last.min(n)).filter_map(|k| Some((k, self.t().entry(k)?.clone()))).collect();
        let mut flow = std::mem::take(&mut self.tab().flow);
        flow.begin(ui.i.now, ui.i.still, &seen.iter().map(|(_, e)| e.path.as_str()).collect());
        // From the top left of the list to where that is in the window.
        let at = (list.x + dx, list.y - self.t().scroll.at);
        let (leaving, left) = flow.leaving(ui.i.now);
        if !leaving.is_empty() {
            let live = std::mem::replace(&mut ui.live, false);
            ui.c.layer(left);
            for l in leaving {
                let c = self.cell(list, 0);
                self.draw_item(ui, &l.e, usize::MAX, rect(at.0 + l.at.0, at.1 + l.at.1, c.w, c.h), pane);
            }
            ui.c.unlayer();
            ui.live = live;
        }
        let (mut drawn, mut late, mut arrived) = (Vec::with_capacity(seen.len()), vec![], true);
        for (k, e) in seen {
            let c = self.cell(list, k);
            let to = (c.x - list.x, c.y - list.y + self.t().scroll.at);
            let p = flow.place(&e.path, to, ui.i.dt);
            arrived &= p.at == to;
            let r = rect(at.0 + p.at.0, at.1 + p.at.1, c.w, c.h);
            if p.new {
                late.push((k, e.clone(), r));
            } else {
                hits.push((k, self.draw_item(ui, &e, k, r, pane)));
            }
            drawn.push((e.path.clone(), p, self.sign_in(r), e));
        }
        if !late.is_empty() {
            ui.c.layer(flow.coming(ui.i.now));
            for (k, e, r) in &late {
                hits.push((*k, self.draw_item(ui, e, *k, *r, pane)));
            }
            ui.c.unlayer();
        }
        ui.out.moving |= flow.end(ui.i.now, drawn, arrived);
        self.tab().flow = flow;
        ui.c.unlayer();
        if ui.i.heard {
            hits.sort_by_key(|h| h.0);
            self.hear_items(ui, list, &hits.iter().map(|h| h.0).collect::<Vec<_>>(), pane, active);
        }
        if n == 0 {
            self.draw_nothing(ui, list, t);
        }
        if active {
            self.mouse(ui, l, &hits);
        }
        if active {
            if let Some(b) = self.around {
                let b = b.offset(0.0, -self.t().scroll.at);
                ui.c.fill(b, 6.0, ui.p.accent.alpha(0.16));
                ui.c.stroke(b, 6.0, 1.0, ui.p.accent.alpha(0.75));
            }
        }
        if self.over.is_some() && self.over == self.t().place.drop_target() {
            ui.c.stroke(list.inset(5.0, 4.0), 12.0, 2.0, ui.p.accent);
        }
        let mut s = self.t().scroll;
        s.run(ui, if pane == 0 { "list" } else { "list_r" }, list, total);
        self.tab().scroll = s;
        ui.unclip();
    }
    fn draw_head(&mut self, ui: &mut Ui, r: Rect) {
        let bin = self.t().place == Place::Bin;
        // As wide as the rows below.
        let c = self.columns(rect(r.x + 8.0, r.y, r.w - 22.0, r.h));
        let v = self.t().view;
        for (n, (name, by)) in [
            (tr("Name"), By::Name),
            (if bin { tr("Date deleted") } else { tr("Date modified") }, By::Date),
            (
                if !self.t().query.is_empty() || self.t().place.is_smart() {
                    tr("Folder")
                } else if bin {
                    tr("Original folder")
                } else {
                    tr("Type")
                },
                By::Kind,
            ),
            (tr("Size"), By::Size),
        ]
        .into_iter()
        .enumerate()
        {
            let a = c[n];
            if a.w < 30.0 {
                continue;
            }
            let i = nth(id("head"), n);
            let b = a.inset(-6.0, 2.0);
            let h = ui.hit(i, rect(b.x, b.y, b.w - if n < 3 { 8.0 } else { 0.0 }, b.h));
            ui.part(i, b, Part::Button, || format!("{} {name}", tr("Sort by")));
            ui.glow(i, b, 8.0, h, false);
            let col = if v.by == by { ui.p.text } else { ui.p.dim };
            let w = ui.width(name, 12.0, 500);
            if n == 3 {
                ui.say_right(name, a, 12.0, 500, col);
            } else {
                ui.say(name, a, 12.0, 500, col);
            }
            if v.by == by {
                let x = if n == 3 { a.right() - w - 14.0 } else { a.x + w + 6.0 };
                ui.c.icon(if v.down { g::DOWN } else { g::UPWARD }, rect(x, a.y, 10.0, a.h), 8.0, ui.p.accent);
            }
            if h.click {
                self.act(Do::By(by), ui);
            }
            // The line between two columns can be moved.
            if n > 0 {
                let grip = rect(a.x - 15.0, r.y, 10.0, r.h);
                if ui.over(grip) && self.held == Held::No {
                    ui.out.cursor = Cursor::Sideways;
                    ui.c.fill(rect(grip.cx(), r.y + 7.0, 1.0, r.h - 14.0), 0.0, ui.p.faint);
                    if ui.i.press[0] {
                        self.held = Held::Column { n: n - 1, from: ui.i.mouse.0, was: self.kept.columns[n - 1] };
                    }
                }
            }
        }
        if let Held::Column { n, from, was } = self.held {
            ui.out.cursor = Cursor::Sideways;
            self.kept.columns[n] = (was - (ui.i.mouse.0 - from)).clamp(56.0, 420.0);
            if !ui.i.down[0] {
                self.held = Held::No;
                self.save();
            }
            ui.out.moving = true;
        }
    }
    /// Name, date, type, size.
    fn columns(&self, r: Rect) -> [Rect; 4] {
        let mut a = rect(r.x + 18.0, r.y, r.w - 42.0, r.h);
        let mut out = [rect(0.0, r.y, 0.0, r.h); 4];
        // In a narrow window the name matters most, then size and date.
        let (mut left, mut show) = (a.w, [false; 3]);
        for n in [2, 0, 1] {
            show[n] = left - self.kept.columns[n] - 14.0 > 190.0;
            left -= if show[n] { self.kept.columns[n] + 14.0 } else { 0.0 };
        }
        for n in (0..3).rev().filter(|n| show[*n]) {
            out[n + 1] = a.cut_right(self.kept.columns[n]);
            a.cut_right(14.0);
        }
        out[0] = a;
        out
    }
    /// The list for somebody who hears it: what each line says from left to right.
    fn hear_items(&mut self, ui: &mut Ui, list: Rect, seen: &[usize], pane: u8, active: bool) {
        let n = self.t().shown.len();
        for &k in seen {
            let Some(e) = self.t().entry(k).cloned() else { continue };
            let i = nth(id(if pane == 0 { "row" } else { "row_r" }), id(&e.path) as usize);
            match ui.poked(i).cloned() {
                Some(Poke::Press) => {
                    self.pick(k, false, false);
                    self.open(false, ui.i.now, &mut ui.out.cmds);
                }
                Some(_) => {
                    self.pick(k, false, false);
                    self.bring(k);
                }
                None => {}
            }
            let film = self.film_of(&e).map(|f| f.line(&ext_of(&e.name)));
            let kind = film.unwrap_or_else(|| e.kind.clone());
            let size = if e.dir { String::new() } else { bytes(e.size) };
            let online = if e.online { tr("Stored online") } else { "" };
            let name = [e.name.as_str(), &kind, &size, &when(e.modified, self.now), online].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
            let (on, at) = (self.t().chosen.contains(&e.path), active && self.mem.focus.is_none() && self.t().at == Some(k));
            ui.part_of(i, self.cell(list, k), Part::Item(on), || name, at, Some((k + 1, n)));
        }
    }
    /// Where the icon is in the place of a thing.
    fn sign_in(&self, r: Rect) -> Rect {
        let v = self.t().view;
        match v.look {
            Look::Details => self.columns(r)[0].cut_left(22.0).center(21.0, 21.0),
            Look::Tiles => r.inset(4.0, 3.0).inset(10.0, 6.0).cut_left(44.0).center(42.0, 42.0),
            Look::Icons => {
                let b = r.inset(4.0, 3.0);
                rect(b.cx() - v.icon / 2.0, b.y + 6.0, v.icon, v.icon)
            }
        }
    }
    fn draw_item(&mut self, ui: &mut Ui, e: &Entry, k: usize, r: Rect, pane: u8) -> Hit {
        let v = self.t().view;
        let (on, at) = (self.t().chosen.contains(&e.path), self.t().at == Some(k) && ui.i.focused && pane == self.active_pane);
        let i = nth(id(if pane == 0 { "item" } else { "item_r" }), id(&e.path) as usize);
        let b = if v.look == Look::Details { rect(r.x, r.y + 1.0, r.w, r.h - 2.0) } else { r.inset(4.0, 3.0) };
        let q = if v.look == Look::Details { 9.0 } else { 14.0 };
        let over = ui.over(b) && matches!(self.held, Held::No | Held::Thing { .. });
        let s = ui.go(i, on as u8 as f32, 26.0);
        let o = ui.go(nth(i, 1), over as u8 as f32, 24.0);
        if s > 0.004 {
            ui.c.fill(b, q, ui.p.accent.alpha(0.24 * s));
            ui.c.stroke(b, q, 1.0, ui.p.accent.alpha(0.38 * s));
        }
        if o > 0.004 {
            ui.c.fill(b, q, ui.p.glow.alpha(ui.p.glow.a * o));
            ui.lit(b, q, 0.45 * o);
        }
        if at && !on {
            ui.c.stroke(b, q, 1.0, ui.p.faint);
        }
        let over_drop = self.over.as_deref().is_some_and(|ov| {
            ov == e.path.as_str()
                || pack::parse_entry_path(&e.path).is_some_and(|(a, i)| e.dir && pack::is_writable_archive(a) && ov == pack::archive_target(a, i))
                || (!self.t().place.is_archive() && !e.dir && pack::is_writable_archive(&e.name) && ov == pack::archive_target(&e.path, ""))
        });
        if over_drop {
            ui.c.fill(b, q, ui.p.accent.alpha(0.25));
            ui.c.stroke(b, q, 1.5, ui.p.accent);
        }
        // What is hidden or was cut is only half there.
        let k = if self.cut.contains(&e.path) {
            0.42
        } else if e.hidden {
            0.55
        } else {
            1.0
        };
        let (text, dim) = (ui.p.text.alpha(ui.p.text.a * k), ui.p.dim.alpha(ui.p.dim.a * k));
        let naming = self.rename.as_ref().is_some_and(|x| x.0 == e.path);
        let found = !self.t().query.is_empty() || self.t().place.is_smart();
        let bin = self.t().place == Place::Bin;
        let tag_colors: Vec<Color> = self.kept.tags.tags_of(&e.path).iter().take(4).filter_map(|tid| self.kept.tags.def(tid).and_then(|d| Color::parse(&d.color_hex))).collect();
        let git_state = self
            .t()
            .place
            .path()
            .and_then(|dir| self.git_info.get(&dir.to_lowercase()))
            .and_then(|o| o.as_ref())
            .and_then(|git| git.statuses.get(&e.name).copied())
            .filter(|s| *s != tags::GitState::Clean);
        let git_dot_col = git_state.map(|s| match s {
            tags::GitState::Modified => ui.p.warn,
            tags::GitState::Untracked => ui.p.good,
            tags::GitState::Clean => ui.p.faint,
        });
        match v.look {
            Look::Details => {
                let c = self.columns(r);
                let mut a = c[0];
                a.cut_left(22.0);
                let icon_box = self.sign_in(r);
                self.draw_sign(ui, e, icon_box, k);
                if let Some(col) = git_dot_col {
                    ui.c.circle(icon_box.right() - 2.0, icon_box.bottom() - 2.0, 3.0, col);
                }
                a.cut_left(11.0);
                if naming {
                    self.draw_naming(ui, rect(a.x - 7.0, r.y + 3.0, a.w.min(420.0), r.h - 6.0), 13.0);
                } else {
                    let mut badges_w = 0.0;
                    if !tag_colors.is_empty() {
                        badges_w += tag_colors.len() as f32 * 10.0 + 6.0;
                    }
                    if git_state.is_some() {
                        badges_w += 18.0;
                    }
                    if e.online {
                        badges_w += 20.0;
                    }
                    if badges_w > 0.0 && a.w > badges_w + 32.0 {
                        let name_w = ui.width(&e.name, 13.0, 400);
                        let badge_x = (a.x + name_w + 8.0).min(a.right() - badges_w);
                        let name_rect = rect(a.x, a.y, (badge_x - a.x - 4.0).max(20.0), a.h);
                        ui.say(&e.name, name_rect, 13.0, 400, text);
                        let mut bx = badge_x;
                        for col in &tag_colors {
                            ui.c.circle(bx + 3.5, a.cy(), 3.4, *col);
                            bx += 10.0;
                        }
                        if !tag_colors.is_empty() {
                            bx += 4.0;
                        }
                        if let Some(st) = git_state {
                            let (sym, col) = match st {
                                tags::GitState::Modified => ("M", ui.p.warn),
                                tags::GitState::Untracked => ("U", ui.p.good),
                                tags::GitState::Clean => ("", ui.p.faint),
                            };
                            ui.say_mid(sym, rect(bx, a.y, 14.0, a.h), 10.5, 700, col);
                            bx += 18.0;
                        }
                        if e.online {
                            ui.c.icon(g::CLOUD, rect(bx, a.y, 16.0, a.h), 12.0, dim);
                        }
                    } else {
                        ui.say(&e.name, a, 13.0, 400, text);
                    }
                }
                ui.say(&when(e.modified, self.now), c[1], 12.5, 400, dim);
                let third = if bin {
                    e.from.clone()
                } else if found {
                    parent_of(&e.path).unwrap_or_default()
                } else {
                    self.film_of(e).map_or_else(|| e.kind.clone(), |f| f.line(&ext_of(&e.name)))
                };
                ui.say(&third, c[2], 12.5, 400, dim);
                if !e.dir || bin {
                    ui.say_right(&bytes(e.size), c[3], 12.5, 400, dim);
                }
            }
            Look::Tiles => {
                let mut a = b.inset(10.0, 6.0);
                a.cut_left(44.0);
                let icon_box = self.sign_in(r);
                self.draw_sign(ui, e, icon_box, k);
                if let Some(col) = git_dot_col {
                    ui.c.circle(icon_box.right() - 3.0, icon_box.bottom() - 3.0, 3.6, col);
                }
                a.cut_left(11.0);
                let mut top = rect(a.x, a.y + 3.0, a.w, 20.0);
                if !tag_colors.is_empty() && !naming && top.w > 48.0 {
                    let dw = tag_colors.len() as f32 * 9.0 + 4.0;
                    let dots = top.cut_right(dw);
                    for (idx, col) in tag_colors.iter().enumerate() {
                        ui.c.circle(dots.x + 4.0 + idx as f32 * 9.0, dots.cy(), 3.0, *col);
                    }
                }
                if naming {
                    self.draw_naming(ui, rect(top.x - 6.0, top.y - 2.0, top.w + 8.0, 25.0), 13.0);
                } else {
                    ui.say(&e.name, top, 13.0, 500, text);
                }
                let sub = match self.film_of(e) {
                    _ if e.dir => when(e.modified, self.now),
                    Some(f) => format!("{} · {}", bytes(e.size), f.line(&ext_of(&e.name))),
                    None => format!("{} · {}", bytes(e.size), e.kind),
                };
                let mut under = rect(a.x, a.y + 24.0, a.w, 18.0);
                if e.online {
                    ui.c.icon(g::CLOUD, under.cut_left(15.0), 11.0, dim);
                    under.cut_left(4.0);
                }
                ui.say(&sub, under, 11.5, 400, dim);
            }
            Look::Icons => {
                let pic = self.sign_in(r);
                let grow = 1.0 + 0.035 * o;
                let shown = self.draw_sign(ui, e, pic.center(v.icon * grow, v.icon * grow), k);
                self.draw_skim(ui, e, shown);
                if let Some(col) = git_dot_col {
                    ui.c.circle(b.right() - 10.0, b.y + 10.0, 3.8, col);
                }
                if !tag_colors.is_empty() {
                    let mut tx = b.x + 10.0;
                    for col in &tag_colors {
                        ui.c.circle(tx, b.y + 10.0, 3.2, *col);
                        tx += 9.0;
                    }
                }
                if e.online {
                    let at = rect(pic.right() - 20.0, pic.bottom() - 20.0, 20.0, 20.0);
                    ui.c.fill(at, 10.0, ui.p.solid.alpha(0.86));
                    ui.c.icon(g::CLOUD, at, 11.0, ui.p.dim);
                }
                let name = rect(b.x + 5.0, pic.bottom() + 7.0, b.w - 10.0, 34.0);
                if naming {
                    self.draw_naming(ui, rect(name.x, name.y, name.w, 26.0), 12.5);
                } else {
                    // Two lines, the second one shortened.
                    let (one, two) = halves(ui, &e.name, name.w, 12.5);
                    ui.say_mid(&one, rect(name.x, name.y, name.w, 17.0), 12.5, 400, text);
                    ui.say_mid(&two, rect(name.x, name.y + 16.0, name.w, 17.0), 12.5, 400, text);
                }
            }
        }
        let over = over && ui.over(b);
        if over {
            ui.out.solid.push(b);
        }
        Hit { over, right: over && ui.i.release[1], middle: over && ui.i.release[2], double: over && ui.i.double, ..Hit::default() }
    }
    fn draw_naming(&mut self, ui: &mut Ui, r: Rect, size: f32) {
        ui.c.fill(r, 7.0, ui.p.solid);
        ui.c.stroke(r, 7.0, 1.5, ui.p.accent);
        let i = id(NAME);
        // The field was made before `mem` came back.
        if let Some(b) = self.mem.boxes.remove(&i) {
            ui.m.boxes.insert(i, b);
        }
        if self.mem.focus.take() == Some(i) {
            ui.m.focus = Some(i);
        }
        let t = ui.field(i, r.inset(7.0, 0.0), "", size);
        let gone = ui.m.focus != Some(i);
        if t.enter || t.escape || gone {
            if let Some(b) = ui.m.boxes.get(&i).cloned() {
                self.mem.boxes.insert(i, b);
            }
            ui.m.focus = None;
            self.end_rename(!t.escape, ui.i.now);
            self.mem.boxes.remove(&i);
        }
    }
    fn draw_nothing(&mut self, ui: &mut Ui, r: Rect, t: f32) {
        let tab = self.t();
        let (gl, one, two, accent_col) = match (&tab.error, tab.loading || tab.searching, tab.query.is_empty(), &tab.place) {
            (Some(e), .., Place::Archive { .. }) if is_encrypted_error(e) => (g::SHIELD, tr("Password-protected archive").to_string(), e.clone(), Some(ui.p.warn)),
            (Some(e), .., Place::Archive { .. }) => (g::WARN, tr("This archive cannot be opened").to_string(), e.clone(), None),
            (Some(e), ..) => (g::WARN, tr("This folder cannot be opened").to_string(), e.clone(), None),
            (_, true, true, _) => return,
            (_, true, false, _) => (g::SEARCH, tr("Searching…").into(), String::new(), None),
            (_, _, false, _) => (g::SEARCH, trf!("Nothing is called “{}”", tab.query), tr("Only names are searched").into(), None),
            _ if self.wish.is_some() && !tab.all.is_empty() => (g::FILE, tr("Nothing here is of the kind that was asked for").into(), tr("The list below shows other kinds").into(), None),
            (_, _, _, Place::Bin) => (g::DELETE, tr("The Recycle Bin is empty").into(), String::new(), None),
            (_, _, _, Place::Archive { archive, .. }) if !pack::is_writable_archive(archive) => (g::ZIP, tr("This archive is empty").into(), tr("Read-only archive format").into(), None),
            (_, _, _, Place::Archive { .. }) => (g::ZIP, tr("This archive is empty").into(), tr("Drop files here or paste to add them").into(), None),
            (_, _, _, Place::Smart(tags::SmartQuery::Tagged(_))) => (g::PIN, tr("No items have this tag").into(), tr("Right-click any file or folder and choose Tag…").into(), None),
            (_, _, _, Place::Smart(_)) => (g::SEARCH, tr("No matching files").into(), tr("Files matching this smart collection appear here").into(), None),
            _ => (g::FOLDER, tr("This folder is empty").into(), tr("Drop files here, or press Ctrl+Shift+N for a folder").into(), None),
        };
        let y = r.cy() - 46.0;
        let icon_col = accent_col.unwrap_or(ui.p.faint);
        ui.c.icon(gl, rect(r.x, y, r.w, 44.0), 38.0, icon_col.alpha(icon_col.a * t));
        ui.say_mid(&one, rect(r.x + 20.0, y + 52.0, r.w - 40.0, 24.0), 15.0, 600, ui.p.dim.alpha(ui.p.dim.a * t));
        ui.say_mid(&two, rect(r.x + 20.0, y + 78.0, r.w - 40.0, 20.0), 12.5, 400, ui.p.faint.alpha(ui.p.faint.a * t));
    }

    /// Choosing, dragging and opening with the mouse.
    fn mouse(&mut self, ui: &mut Ui, l: &Layout, hits: &[(usize, Hit)]) {
        let (x, y) = ui.i.mouse;
        let scroll = self.t().scroll.at;
        let bar = x > l.list.right() - 14.0;
        let over = hits.iter().find(|h| h.1.over).map(|h| h.0);
        let inside = ui.over(l.list) && !bar && ui.m.active.is_none();
        if inside && ui.i.press[0] {
            self.slow = None;
            match over {
                Some(n) => {
                    if ui.out.tactile.is_none() {
                        ui.out.tactile = Some(crate::ui::Tactile::Click);
                    }
                    let path = self.t().entry(n).map(|e| e.path.clone()).unwrap_or_default();
                    let naming = self.rename.as_ref().is_some_and(|r| r.0 == path);
                    let was = self.t().chosen.contains(&path);
                    if !naming {
                        if !was || ui.i.ctrl || ui.i.shift {
                            self.pick(n, ui.i.ctrl, ui.i.shift);
                        }
                        self.held = Held::Thing { n, from: (x, y), was };
                    }
                    if ui.i.double && !naming && !ui.i.ctrl {
                        self.held = Held::No;
                        self.pick(n, false, false);
                        self.open(false, ui.i.now, &mut ui.out.cmds);
                        return;
                    }
                }
                None if self.one() => self.tab().chosen.clear(),
                None => {
                    self.base = if ui.i.ctrl { self.t().chosen.clone() } else { HashSet::new() };
                    self.tab().chosen = self.base.clone();
                    self.held = Held::Around { x, y: y + scroll };
                }
            }
        }
        match self.held {
            Held::Thing { n, from, was } => {
                if ui.i.down[0] && (x - from.0).hypot(y - from.1) > 6.0 {
                    self.held = Held::No;
                    if self.t().place != Place::Bin && !self.t().place.is_archive() {
                        let p = self.t().paths();
                        self.asks.push(Ask::Drag(p));
                    }
                } else if !ui.i.down[0] {
                    self.held = Held::No;
                    if was && !ui.i.ctrl && !ui.i.shift && !ui.i.double {
                        let alone = self.t().chosen.len() == 1;
                        self.pick(n, false, false);
                        // The name of the one thing that is chosen, clicked again.
                        if alone && self.wish.is_none() && self.t().view.look == Look::Details && x < self.columns(self.cell(l.list, n))[0].right() && x > l.list.x + 50.0 {
                            self.slow = self.t().entry(n).map(|e| (e.path.clone(), ui.i.now + 0.6));
                        }
                    }
                }
            }
            Held::Around { x: ax, y: ay } => {
                let by = y + scroll;
                let r = rect(ax.min(x), ay.min(by), (x - ax).abs(), (by - ay).abs());
                if r.w > 3.0 || r.h > 3.0 {
                    let new: Vec<String> = (0..self.t().shown.len())
                        .filter(|k| {
                            let c = self.cell(l.list, *k).offset(0.0, scroll);
                            c.x < r.right() && c.right() > r.x && c.y < r.bottom() && c.bottom() > r.y
                        })
                        .filter_map(|k| self.t().entry(k))
                        .map(|e| e.path.clone())
                        .collect();
                    self.tab().chosen = self.base.iter().cloned().chain(new).collect();
                    self.around = Some(r);
                    // At the edge the list goes on.
                    let push = if y < l.list.y + 20.0 {
                        y - l.list.y - 20.0
                    } else if y > l.list.bottom() - 20.0 {
                        y - l.list.bottom() + 20.0
                    } else {
                        0.0
                    };
                    if push != 0.0 {
                        self.tab().scroll.to += push * ui.i.dt * 14.0;
                        ui.out.moving = true;
                    }
                }
                if !ui.i.down[0] {
                    self.held = Held::No;
                    self.around = None;
                }
            }
            _ => {}
        }
        if inside && ui.i.release[1] {
            match over {
                Some(n) => {
                    if !self.t().entry(n).is_some_and(|e| self.t().chosen.contains(&e.path)) {
                        self.pick(n, false, false);
                    }
                }
                None => self.tab().chosen.clear(),
            }
            if ui.i.shift {
                self.act(Do::More, ui);
            } else {
                self.menu_here((x, y), ui.i.now);
            }
        }
        if inside && ui.i.release[2] {
            if let Some(e) = over.and_then(|n| self.t().entry(n)).cloned() {
                if let Some((a, inner)) = pack::parse_entry_path(&e.path) {
                    if e.dir {
                        self.add_tab(Place::archive(a, inner), ui.i.now);
                    }
                } else if e.dir {
                    self.add_tab(Place::Folder(e.path), ui.i.now);
                } else if self.wish.is_none() && !self.t().place.is_archive() && pack::is_archive_ext(&e.name) {
                    self.add_tab(Place::archive(e.path, ""), ui.i.now);
                }
            }
        }
    }

    fn draw_home(&mut self, ui: &mut Ui, r: Rect) {
        let t = ui.since(self.t().came, 0.30);
        ui.clip(r);
        ui.c.layer(t);
        let mut a = rect(r.x + 24.0, r.y + 18.0 - self.t().scroll.at + (1.0 - t) * 10.0, r.w - 48.0, 1e4);
        let top = a.y;
        let hour = words::civil(self.now).3;
        let part = match hour {
            5..=11 => tr("Good morning"),
            12..=17 => tr("Good afternoon"),
            _ => tr("Good evening"),
        };
        let hi = if self.user.is_empty() { part.to_string() } else { format!("{part}, {}", self.user) };
        ui.say(&hi, a.cut_top(34.0), 23.0, 600, ui.p.text);
        a.cut_top(14.0);
        let mut act = None;
        let spots: Vec<Spot> = self.spots.iter().cloned().chain(self.kept.pins.iter().map(|p| Spot { name: name_of(p).into(), path: p.clone(), glyph: g::FOLDER })).collect();
        let cols = ((a.w / 150.0) as usize).clamp(2, 8);
        let w = a.w / cols as f32;
        for (n, s) in spots.iter().enumerate() {
            let c = rect(a.x + (n % cols) as f32 * w, a.y + (n / cols) as f32 * 118.0, w - 10.0, 108.0);
            let i = nth(id("spot"), n);
            let h = ui.hit(i, c);
            ui.part(i, c, Part::Button, || s.name.clone());
            let o = ui.go(i, if h.held { 1.6 } else { h.over as u8 as f32 }, 20.0);
            ui.c.fill(c, 16.0, ui.p.card.alpha(ui.p.card.a * (1.0 + 0.9 * o)));
            ui.top_sheen(c, 16.0);
            ui.c.stroke(c, 16.0, 1.0, Color::WHITE.alpha(0.05));
            ui.lit(c, 16.0, 0.7);
            let up = ui.go(nth(i, 1), if h.over { 3.0 } else { 0.0 }, 16.0);
            folder(ui, rect(c.cx() - 26.0, c.y + 15.0 - up, 52.0, 52.0), Some(s.glyph).filter(|g| *g != g::FOLDER), 1.0);
            ui.say_mid(&s.name, rect(c.x + 6.0, c.bottom() - 34.0, c.w - 12.0, 22.0), 13.0, 500, ui.p.text);
            if h.click {
                act = Some(Do::Go(Place::Folder(s.path.clone())));
            }
            if h.middle {
                act = Some(Do::TabOf(Place::Folder(s.path.clone())));
            }
        }
        a.cut_top(spots.len().div_ceil(cols) as f32 * 118.0 + 10.0);
        if !self.recent.is_empty() {
            ui.say(tr("Recent"), a.cut_top(28.0), 14.0, 600, ui.p.dim);
        }
        let mut open = None;
        for (n, e) in self.recent.clone().iter().enumerate() {
            let c = a.cut_top(44.0);
            let i = nth(id("recent"), n);
            let b = rect(c.x - 10.0, c.y + 1.0, c.w + 20.0, c.h - 2.0);
            let h = ui.hit(i, b);
            ui.glow(i, b, 11.0, h, false);
            ui.part(i, b, Part::Button, || e.name.clone());
            let mut q = c;
            self.draw_sign(ui, e, q.cut_left(30.0).center(28.0, 28.0), 1.0);
            q.cut_left(12.0);
            ui.say_right(&when(e.modified, self.now), q.cut_right(130.0), 12.0, 400, ui.p.dim);
            ui.say(&e.name, rect(q.x, q.y + 4.0, q.w, 20.0), 13.0, 500, ui.p.text);
            ui.say(&parent_of(&e.path).unwrap_or_default(), rect(q.x, q.y + 22.0, q.w, 17.0), 11.5, 400, ui.p.faint);
            if h.click {
                open = Some(e.path.clone());
            }
            if h.right {
                if let Some(up) = parent_of(&e.path) {
                    self.menu = Some((Menu::new(ui.i.mouse, vec![Item::new(g::FOLDER, tr("Open file location"), Do::Go(Place::Folder(up)))], ui.i.now), "recent".into()));
                }
            }
        }
        if let Some(p) = open {
            if let Some(w) = &self.wish {
                match w.mode {
                    WishKind::Open => {
                        let is_dir = self.recent.iter().any(|e| e.path == p && e.dir);
                        if is_dir {
                            self.go(Place::Folder(p), ui.i.now);
                        } else {
                            self.hand_over(vec![p], &mut ui.out.cmds);
                        }
                    }
                    WishKind::Save => {
                        let leaf = name_of(&p).to_string();
                        if !leaf.is_empty() {
                            self.save_name = leaf.clone();
                            self.mem.boxes.insert(id(SAVE_NAME), TextBox::new(&leaf));
                        }
                        if let Some(up) = parent_of(&p) {
                            self.go(Place::Folder(up), ui.i.now);
                            self.tab().want = vec![p];
                        }
                    }
                    WishKind::Folder => {
                        if let Some(up) = parent_of(&p) {
                            self.go(Place::Folder(up), ui.i.now);
                        }
                    }
                }
            } else if pack::is_archive_ext(&p) {
                self.go(Place::archive(p, ""), ui.i.now);
            } else {
                self.asks.push(Ask::Open(vec![p]));
            }
        }
        ui.c.unlayer();
        let total = a.y - top + 40.0;
        let mut s = self.t().scroll;
        s.run(ui, "home", r, total);
        self.tab().scroll = s;
        ui.unclip();
        if let Some(d) = act {
            self.act(d, ui);
        }
    }
    fn menu_drive(&mut self, n: usize, ui: &mut Ui) {
        let Some(d) = self.drives.get(n).filter(|d| !d.foreign) else { return };
        let (to, path) = (Place::Folder(d.path.clone()), d.path.clone());
        let mut m = vec![Item::new(g::FOLDER, tr("Open"), Do::Go(to.clone())), Item::new(g::ADD, tr("Open in a new tab"), Do::TabOf(to))];
        if self.wish.is_none() && !d.volume.is_empty() {
            m.push(Item::new(g::DRIVE, tr("Format…"), Do::Format(path.clone())).alarm().apart());
        }
        m.push(Item::new(g::INFO, tr("Properties"), Do::PropertiesOf(path.clone())).apart());
        m.push(Item::new(g::MORE, tr("Show more options"), Do::MoreOf(path)));
        self.menu = Some((Menu::new(ui.i.mouse, m, ui.i.now), "drive".into()));
    }
    fn draw_pc(&mut self, ui: &mut Ui, r: Rect) {
        let t = ui.since(self.t().came, 0.30);
        ui.clip(r);
        ui.c.layer(t);
        let mut a = rect(r.x + 24.0, r.y + 18.0 - self.t().scroll.at, r.w - 48.0, 1e4);
        let top = a.y;
        ui.say(tr("Disks and devices"), a.cut_top(30.0), 16.0, 600, ui.p.text);
        a.cut_top(10.0);
        let cols = ((a.w / 280.0) as usize).max(1);
        let w = a.w / cols as f32;
        let mut act = None;
        for (n, d) in self.drives.clone().iter().enumerate() {
            let c = rect(a.x + (n % cols) as f32 * w, a.y + (n / cols) as f32 * 112.0, w - 12.0, 100.0);
            let i = nth(id("disk"), n);
            let h = ui.hit(i, c);
            ui.part(i, c, Part::Button, || format!("{}, {}", d.name, tr("{} free").replace("{}", &bytes(d.free))));
            let o = ui.go(i, h.over as u8 as f32, 20.0);
            ui.c.fill(c, 18.0, ui.p.card.alpha(ui.p.card.a * (1.0 + 0.8 * o)));
            ui.top_sheen(c, 18.0);
            ui.c.stroke(c, 18.0, 1.0, Color::WHITE.alpha(0.05));
            ui.lit(c, 18.0, 0.7);
            let mut q = c.inset(18.0, 0.0);
            let ring = q.cut_left(58.0);
            if d.total > 0 {
                let used = 1.0 - d.free as f32 / d.total as f32;
                let u = ui.go(nth(i, 1), used * t, 5.0);
                let col = if used > 0.92 {
                    ui.p.bad
                } else if used > 0.8 {
                    ui.p.warn
                } else {
                    ui.p.accent
                };
                ui.c.arc(ring.cx(), ring.cy(), 25.0, 5.0, (0.0, 1.0), ui.p.track);
                ui.c.arc(ring.cx(), ring.cy(), 25.0, 5.0, (0.0, u), col);
            }
            ui.c.icon(
                if d.foreign {
                    g::PHONE
                } else if d.removable {
                    g::USB
                } else {
                    g::DRIVE
                },
                ring,
                19.0,
                ui.p.text,
            );
            q.cut_left(16.0);
            ui.say(&d.name, rect(q.x, c.y + 26.0, q.w, 22.0), 14.5, 600, ui.p.text);
            let sub = if d.foreign {
                tr("Opens in Windows Explorer").to_string()
            } else if d.total > 0 {
                trf!("{} free of {}", bytes(d.free), bytes(d.total))
            } else if d.blank {
                tr("Not formatted").into()
            } else {
                tr("Empty").into()
            };
            ui.say(&sub, rect(q.x, c.y + 50.0, q.w, 20.0), 12.5, 400, ui.p.dim);
            if h.click {
                if d.foreign {
                    self.asks.push(Ask::Foreign(d.path.clone()));
                } else if d.blank && !d.volume.is_empty() && self.wish.is_none() {
                    act = Some(Do::Format(d.path.clone()));
                } else {
                    act = Some(Do::Go(Place::Folder(d.path.clone())));
                }
            }
            if h.right {
                self.menu_drive(n, ui);
            }
            if h.middle && !d.foreign {
                act = Some(Do::TabOf(Place::Folder(d.path.clone())));
            }
        }
        a.cut_top(self.drives.len().div_ceil(cols) as f32 * 112.0);
        ui.c.unlayer();
        let mut s = self.t().scroll;
        s.run(ui, "pc", r, a.y - top + 40.0);
        self.tab().scroll = s;
        ui.unclip();
        if let Some(d) = act {
            self.act(d, ui);
        }
    }

    fn draw_pane(&mut self, ui: &mut Ui, r: Rect) {
        ui.card(r, 16.0);
        let v: Vec<Entry> = self.t().chosen().into_iter().cloned().collect();
        let mut a = r.inset(18.0, 18.0);
        match v.as_slice() {
            [] => {
                ui.say_mid(tr("Select something to see its details"), rect(a.x, r.cy() - 12.0, a.w, 24.0), 12.5, 400, ui.p.faint);
            }
            [e] => {
                let pic = a.cut_top(a.w.min(a.h * 0.45));
                let shown = self.draw_sign(ui, e, if e.dir { pic.center(110.0, 110.0) } else { pic }, 1.0);
                self.draw_skim(ui, e, shown);
                a.cut_top(16.0);
                ui.c.paragraph(&e.name, a.cut_top(44.0), Text { size: 15.0, weight: 600, color: ui.p.text, align: Align::Left });
                a.cut_top(8.0);
                let mut rows = vec![(tr("Type"), if e.kind.is_empty() { tr("Folder").into() } else { e.kind.clone() })];
                if !e.dir {
                    rows.push((tr("Size"), format!("{} ({})", bytes(e.size), words::count(e.size))));
                }
                if let Some(f) = self.film_of(e) {
                    if f.secs > 0.0 {
                        rows.push((tr("Length"), films::clock(f.secs)));
                    }
                    if f.w > 0 {
                        rows.push((tr("Picture"), f.long()));
                    }
                }
                rows.push((tr("Modified"), words::long_date(e.modified)));
                rows.push((tr("Created"), words::long_date(e.created)));
                let loc = if let Some((a, inner)) = pack::parse_entry_path(&e.path) {
                    pack::inner_parent(inner).filter(|p| !p.is_empty()).map_or_else(|| name_of(a).to_string(), |p| format!("{}\\{}", name_of(a), p.replace('/', "\\")))
                } else if e.from.is_empty() {
                    parent_of(&e.path).unwrap_or_default()
                } else {
                    e.from.clone()
                };
                rows.push((if pack::parse_entry_path(&e.path).is_some() { tr("Archive") } else { tr("Folder") }, loc));
                for (k, s) in rows {
                    if a.h < 40.0 {
                        break;
                    }
                    ui.say(k, a.cut_top(17.0), 11.5, 500, ui.p.faint);
                    ui.say(&s, a.cut_top(20.0), 12.5, 400, ui.p.text);
                    a.cut_top(6.0);
                }
                if self.wish.is_none() && pack::parse_entry_path(&e.path).is_none() && self.t().place != Place::Bin && a.h >= 42.0 {
                    ui.say(tr("Tags"), a.cut_top(17.0), 11.5, 500, ui.p.faint);
                    let row = a.cut_top(24.0);
                    let defs = self.kept.tags.defs.clone();
                    let mut toggled = None;
                    for (idx, def) in defs.iter().enumerate() {
                        let cx = row.x + 10.0 + idx as f32 * 24.0;
                        if cx + 10.0 > row.right() {
                            break;
                        }
                        let dot_r = rect(cx - 10.0, row.cy() - 10.0, 20.0, 20.0);
                        let did = nth(id("pane_tag"), idx);
                        let h = ui.hit(did, dot_r);
                        let active = self.kept.tags.has_tag(&e.path, &def.id);
                        ui.part(did, dot_r, Part::Toggle(active), || def.name.clone());
                        let col = Color::parse(&def.color_hex).unwrap_or(ui.p.accent);
                        if active {
                            ui.c.circle(cx, row.cy(), 8.5, col.alpha(0.28));
                            ui.c.stroke(rect(cx - 8.5, row.cy() - 8.5, 17.0, 17.0), 8.5, 1.5, col);
                        } else if h.over {
                            ui.c.circle(cx, row.cy(), 8.0, ui.p.glow);
                        }
                        ui.c.circle(cx, row.cy(), if active { 5.0 } else { 4.2 }, col);
                        ui.tip(did, dot_r, h.over, &def.name);
                        if h.click {
                            toggled = Some(def.id.clone());
                        }
                    }
                    if let Some(tid) = toggled {
                        self.kept.tags.toggle(&e.path, &tid);
                        self.save();
                        self.arrange();
                    }
                    a.cut_top(6.0);
                }
                if e.online && a.h >= 60.0 {
                    ui.say(tr("Stored online"), a.cut_top(17.0), 11.5, 500, ui.p.faint);
                    a.cut_top(4.0);
                    let b = a.cut_top(30.0);
                    self.draw_fetch(ui, "pane_fetch", rect(b.x, b.y, b.w.min(190.0), b.h), e);
                } else if !e.dir && pack::parse_entry_path(&e.path).is_none() && a.h >= 72.0 {
                    a.cut_top(6.0);
                    self.draw_checksums_block(ui, a, &e.path);
                }
            }
            v => {
                let size: u64 = v.iter().map(|e| e.size).sum();
                for (n, e) in v.iter().take(3).enumerate().rev() {
                    let d = n as f32 * 14.0;
                    self.draw_sign(ui, e, rect(a.cx() - 60.0 + d, a.y + 30.0 + d, 96.0, 96.0), 1.0);
                }
                a.cut_top(180.0);
                ui.say(&items(v.len()), a.cut_top(26.0), 16.0, 600, ui.p.text);
                ui.say(&trf!("{} in the files", bytes(size)), a.cut_top(22.0), 12.5, 400, ui.p.dim);
            }
        }
    }
    /// What a program asked for, and the answer.
    fn draw_answer(&mut self, ui: &mut Ui, r: Rect, w: &Wish) {
        let mut a = rect(r.x + 6.0, r.y + 12.0, r.w - 12.0, 34.0);
        let btn_w = if w.mode == WishKind::Folder { 132.0 } else { 112.0 };
        let btn_r = a.cut_right(btn_w);
        a.cut_right(8.0);
        if ui.button("never mind", a.cut_right(88.0), tr("Cancel"), false, true) {
            ui.out.cmds.push(Cmd::Close);
        }
        a.cut_right(8.0);
        let b = a.cut_right(34.0);
        if ui.icon_button("windows", b, g::WINDOW, tr("Use the window of Windows instead"), true) {
            self.asks.push(Ask::Answer(Answer::Windows));
            ui.out.cmds.push(Cmd::Close);
        }
        a.cut_right(8.0);
        if w.mode != WishKind::Folder && !w.kinds.is_empty() && a.w > 330.0 {
            let on = w.kinds.get(w.kind).map_or(tr("All files"), |k| Wish::label(k));
            let wide = 37.0 + ui.width(on, 12.5, 500);
            let c = a.cut_right(wide.min(220.0));
            if ui.chip("kinds", c.x, c.y + 1.0, None, on, true, false).1 {
                let mut m: Vec<Item<Do>> = w.kinds.iter().enumerate().map(|(n, k)| Item::new(if n == w.kind { g::CHECK } else { ' ' }, Wish::label(k), Do::Of(n))).collect();
                if (w.kind == w.kinds.len() || w.ends().is_some()) && !w.kinds.iter().any(|k| k.contains("*.*")) {
                    m.push(Item::new(if w.kind == w.kinds.len() { g::CHECK } else { ' ' }, tr("All files"), Do::Of(w.kinds.len())));
                }
                self.menu = Some((Menu::new((c.x, c.y - 10.0 - 34.0 * m.len() as f32), m, ui.i.now), "kinds".into()));
            }
            a.cut_right(10.0);
        }
        let files = if w.mode == WishKind::Save {
            if let Some(b) = self.mem.boxes.remove(&id(SAVE_NAME)) {
                ui.m.boxes.insert(id(SAVE_NAME), b);
            }
            let in_folder = matches!(self.t().place, Place::Folder(_));
            if !in_folder && a.w > 260.0 {
                let hint_txt = tr("Open a folder to save here");
                let hw = (ui.width(hint_txt, 12.0, 500) + 12.0).min(a.w * 0.45);
                ui.say_right(hint_txt, a.cut_right(hw), 12.0, 500, ui.p.dim);
                a.cut_right(8.0);
            }
            ui.c.fill(a, 9.0, ui.p.well);
            let typed = ui.field(id(SAVE_NAME), a.inset(10.0, 0.0), tr("File name"), 13.0);
            let current_name = ui.typed(id(SAVE_NAME)).to_string();
            self.save_name = current_name.clone();
            let trimmed = current_name.trim();
            let bad_err = (!trimmed.is_empty()).then(|| words::bad_name(trimmed)).flatten();
            let stroke_col = if bad_err.is_some() {
                ui.p.bad
            } else if ui.m.focus == Some(id(SAVE_NAME)) {
                ui.p.accent
            } else {
                ui.p.line
            };
            ui.c.stroke(a, 9.0, if bad_err.is_some() { 1.5 } else { 1.0 }, stroke_col);
            if let Some(err) = bad_err {
                ui.tip(id(SAVE_NAME), a, ui.over(a), err);
            } else if !in_folder {
                ui.tip(id(SAVE_NAME), a, ui.over(a), tr("Open a folder to save here"));
            }
            if typed.escape {
                ui.m.focus = None;
            }
            let files = self.answer_with(&current_name);
            if typed.enter && !files.is_empty() {
                self.hand_over(files, &mut ui.out.cmds);
                return;
            }
            files
        } else {
            let files = self.answer_with("");
            let (s, col) = match (w.mode, files.as_slice()) {
                (WishKind::Folder, [one]) => (one.clone(), ui.p.text),
                (WishKind::Folder, _) => (tr("Open a folder or choose one").to_string(), ui.p.dim),
                (_, []) if w.many => (tr("Choose one or more files").to_string(), ui.p.dim),
                (_, []) => (tr("Choose a file").to_string(), ui.p.dim),
                (_, [one]) => (name_of(one).to_string(), ui.p.text),
                (_, v) => (trf!("{} files, {}", v.len(), bytes(self.t().chosen().iter().filter(|e| !e.dir).map(|e| e.size).sum())), ui.p.text),
            };
            ui.say(&s, a, 13.0, 500, col);
            files
        };
        let one_dir = matches!(w.mode, WishKind::Open | WishKind::Save) && files.is_empty() && self.t().place != Place::Bin && self.t().chosen().len() == 1 && self.t().chosen()[0].dir;
        let action_label = match w.mode {
            WishKind::Save if one_dir => tr("Open folder"),
            WishKind::Save => tr("Save"),
            WishKind::Folder => tr("Choose folder"),
            WishKind::Open if one_dir => tr("Open folder"),
            WishKind::Open => tr("Choose"),
        };
        let can_submit = !files.is_empty() || one_dir;
        if ui.button("answer", btn_r, action_label, true, can_submit) {
            if one_dir {
                self.act(Do::Open, ui);
            } else {
                match w.mode {
                    WishKind::Save | WishKind::Folder => self.hand_over(files, &mut ui.out.cmds),
                    WishKind::Open => self.act(Do::Open, ui),
                }
            }
        }
    }
    fn draw_status(&mut self, ui: &mut Ui, r: Rect) {
        match self.wish.clone() {
            Some(w) => self.draw_answer(ui, r, &w),
            None => self.draw_count(ui, r),
        }
        self.draw_news(ui, r);
    }
    fn draw_count(&mut self, ui: &mut Ui, r: Rect) {
        let a = r.inset(6.0, 0.0);
        let t = self.t();
        let mut s = match (&t.place, t.query.is_empty()) {
            (Place::Home | Place::Pc, true) => String::new(),
            _ if t.searching => trf!("{} so far…", items(t.shown.len())),
            _ => items(t.shown.len()),
        };
        let v = t.chosen();
        if !v.is_empty() {
            let size: u64 = v.iter().filter(|e| !e.dir).map(|e| e.size).sum();
            s += &format!("    {}", trf!("{} selected", v.len()));
            if size > 0 {
                s += &format!(", {}", bytes(size));
            }
        }
        ui.say(&s, a, 12.0, 400, ui.p.dim);
        if let Some(d) = t.place.path().and_then(|p| self.drives.iter().filter(|d| d.total > 0).find(|d| p.to_lowercase().starts_with(&d.path.to_lowercase()))) {
            ui.say_right(&trf!("{} free", bytes(d.free)), a, 12.0, 400, ui.p.faint);
        } else if t.place.is_writable_archive() {
            ui.say_right(tr("ZIP archive"), a, 12.0, 400, ui.p.faint);
        } else if t.place.is_archive() {
            ui.say_right(tr("Archive (read-only)"), a, 12.0, 400, ui.p.faint);
        } else if t.place.is_smart() {
            ui.say_right(tr("Smart collection"), a, 12.0, 400, ui.p.faint);
        }
    }
    /// What is being done, and what came of it.
    fn draw_news(&mut self, ui: &mut Ui, r: Rect) {
        if let Some((s, at, _)) = self.say.as_ref().filter(|s| s.1 > self.heard_at) {
            ui.out.aloud = Some(s.clone());
            self.heard_at = *at;
        }
        if let Some(op) = self.active_ops.last().cloned() {
            let show = op.total > 0 || ui.i.now - op.started >= 0.25;
            if !show {
                ui.again(op.started + 0.26);
            } else {
                let k = ui.since(op.started, 0.2);
                let text = if op.current.is_empty() {
                    op.label.to_string()
                } else if op.total > 0 {
                    format!("{} {} ({}/{})", op.label, op.current, op.done, op.total)
                } else {
                    format!("{} {}", op.label, op.current)
                };
                let w = (ui.width(&text, 13.0, 500) + 114.0).clamp(240.0, (ui.size.0 - 40.0).max(240.0));
                let b = rect((ui.size.0 - w) / 2.0, r.y - 48.0 + (1.0 - k) * 10.0, w, 40.0);
                ui.c.layer(k);
                ui.float(b, 20.0);
                let t = ((ui.i.now - op.started) * 0.9).fract() as f32;
                ui.c.arc(b.x + 22.0, b.cy(), 7.0, 2.2, (0.0, 1.0), ui.p.track);
                if op.total > 0 {
                    let frac = (op.done as f32 / op.total as f32).clamp(0.0, 1.0);
                    ui.c.arc(b.x + 22.0, b.cy(), 7.0, 2.2, (0.0, frac), ui.p.accent);
                } else {
                    for (a, z) in [(t, (t + 0.3).min(1.0)), (0.0, (t - 0.7).max(0.0))] {
                        ui.c.arc(b.x + 22.0, b.cy(), 7.0, 2.2, (a, z), ui.p.accent);
                    }
                    ui.again(ui.i.now + 0.016);
                }
                ui.say(&text, rect(b.x + 40.0, b.y, b.w - 80.0, b.h), 13.0, 500, ui.p.text);
                if ui.icon_button("cancel_op", rect(b.right() - 36.0, b.cy() - 14.0, 28.0, 28.0), g::CLOSE, tr("Cancel"), true) {
                    self.asks.push(Ask::CancelOp(op.id));
                }
                ui.c.unlayer();
            }
        }
        if let Some((s, at, bad)) = self.say.clone() {
            let age = ui.i.now - at;
            if age > 4.5 {
                self.say = None;
            } else {
                let k = ui.since(at, 0.2).min(1.0 - ease(((age - 4.2) / 0.3) as f32));
                let w = ui.width(&s, 13.0, 500) + 40.0;
                let w = w.min(ui.size.0 - 40.0);
                let b = rect((ui.size.0 - w) / 2.0, r.y - 46.0 + (1.0 - k) * 10.0, w, 38.0);
                ui.c.layer(k);
                ui.float(b, 19.0);
                ui.say_mid(&s, b.inset(14.0, 0.0), 13.0, 500, if bad { ui.p.bad } else { ui.p.text });
                ui.c.unlayer();
                if age > 4.2 {
                    ui.out.moving = true;
                } else {
                    ui.again(at + 4.21);
                }
            }
        }
    }
    fn draw_conflict(&mut self, ui: &mut Ui, size: (f32, f32)) {
        let Some(mut c) = self.conflict.clone() else { return };
        for k in &ui.i.keys {
            if *k == Key::Escape {
                self.asks.push(Ask::ResolveConflict { id: c.id, choice: ConflictChoice::Cancel, apply_all: c.apply_all });
                self.conflict = None;
                return;
            }
        }
        let t = ui.since(c.born, 0.2);
        ui.c.fill(rect(0.0, 0.0, size.0, size.1), 0.0, Color::BLACK.alpha(0.38 * t));
        let (w, h) = ((size.0 - 40.0).min(480.0), 218.0);
        let r = rect((size.0 - w) / 2.0, (size.1 - h) / 2.0 + (1.0 - t) * 12.0, w, h);
        ui.c.layer(t);
        ui.float(r, 20.0);
        let mut a = r.inset(22.0, 18.0);
        let title = if c.is_dir { tr("Folder already exists") } else { tr("File already exists") };
        ui.say(title, a.cut_top(26.0), 16.0, 600, ui.p.text);
        a.cut_top(4.0);
        ui.say(name_of(&c.path), a.cut_top(22.0), 13.5, 500, ui.p.text);
        ui.say(&parent_of(&c.path).unwrap_or_default(), a.cut_top(20.0), 12.0, 400, ui.p.dim);
        a.cut_top(12.0);
        let mut row = a.cut_top(28.0);
        if ui.toggle(id("conflict_all"), row.cut_left(42.0), c.apply_all) {
            c.apply_all = !c.apply_all;
            self.conflict = Some(c.clone());
        }
        row.cut_left(8.0);
        ui.say(tr("Apply to all remaining items"), row, 12.5, 400, ui.p.dim);
        a.cut_top(14.0);
        let mut btns = a.cut_top(34.0);
        let mut picked = None;
        for (key, label, choice, strong) in [
            ("c_replace", tr("Replace"), ConflictChoice::Replace, true),
            ("c_keep", tr("Keep both"), ConflictChoice::KeepBoth, false),
            ("c_skip", tr("Skip"), ConflictChoice::Skip, false),
            ("c_cancel", tr("Cancel"), ConflictChoice::Cancel, false),
        ] {
            let bw = (btns.w / 4.0 - 6.0).max(70.0);
            if ui.button(key, btns.cut_left(bw), label, strong, true) {
                picked = Some(choice);
            }
            btns.cut_left(8.0);
        }
        ui.c.unlayer();
        if let Some(choice) = picked {
            self.asks.push(Ask::ResolveConflict { id: c.id, choice, apply_all: c.apply_all });
            self.conflict = None;
        }
    }
    /// A large look at one thing (or 2-file visual diff), with the space bar.
    fn draw_glance(&mut self, ui: &mut Ui, size: (f32, f32)) {
        let Some((target, at)) = self.glance.clone() else { return };
        // The key that opened it is still here in its first frame.
        let keys = if ui.i.now > at { ui.i.keys.clone() } else { vec![] };
        match target {
            GlanceTarget::Diff { left, right, lines } => {
                for k in keys {
                    match k {
                        Key::Escape | Key::Space => {
                            self.glance = None;
                            return;
                        }
                        Key::PageDown => self.glance_scroll.to += (size.1 - 180.0).max(120.0),
                        Key::PageUp => self.glance_scroll.to -= (size.1 - 180.0).max(120.0),
                        _ => {}
                    }
                }
                let t = ui.since(at, 0.22);
                ui.c.fill(rect(0.0, 0.0, size.0, size.1), 0.0, Color::BLACK.alpha(0.45 * t));
                let (w, h) = ((size.0 - 90.0).min(1180.0), size.1 - 90.0);
                let r = rect((size.0 - w) / 2.0, (size.1 - h) / 2.0, w, h);
                let k = 0.94 + 0.06 * t;
                ui.c.layer(t);
                let r = r.center(w * k, h * k);
                ui.float(r, 22.0);
                let mut a = r.inset(20.0, 14.0);
                let head = a.cut_top(34.0);
                let title = trf!("Diff: {} ↔ {}", name_of(&left), name_of(&right));
                ui.say(&title, rect(head.x, head.y, (head.w - 220.0).max(80.0), head.h), 14.5, 600, ui.p.text);
                if let Some(ref dl) = lines {
                    let added = dl.iter().filter(|l| l.kind == preview::DiffKind::Added).count();
                    let removed = dl.iter().filter(|l| l.kind == preview::DiffKind::Removed).count();
                    let stats = if added == 0 && removed == 0 { tr("Identical").to_string() } else { format!("+{added}  −{removed}") };
                    ui.say_right(&stats, rect(head.x, head.y, (head.w - 42.0).max(40.0), head.h), 12.5, 600, if added + removed == 0 { ui.p.good } else { ui.p.dim });
                }
                if ui.icon_button("unglance", head.right_part(32.0), g::CLOSE, "", true) {
                    self.glance = None;
                }
                a.cut_top(8.0);
                ui.c.fill(a, 12.0, ui.p.well);
                match lines {
                    None => {
                        ui.say_mid(tr("Comparing files…"), a, 13.0, 400, ui.p.dim);
                    }
                    Some(dl) if dl.is_empty() => {
                        ui.say_mid(tr("Files are empty and identical"), a, 13.0, 400, ui.p.dim);
                    }
                    Some(dl) => {
                        let inner = a.inset(10.0, 10.0);
                        let line_h = 20.0;
                        let total = dl.len() as f32 * line_h + 20.0;
                        ui.clip(a);
                        let first = ((self.glance_scroll.at - 10.0) / line_h).floor().max(0.0) as usize;
                        let vis = (a.h / line_h).ceil() as usize + 2;
                        for (idx, line) in dl.iter().enumerate().skip(first).take(vis) {
                            let ly = inner.y + idx as f32 * line_h - self.glance_scroll.at;
                            let row = rect(inner.x, ly, (inner.w - 14.0).max(40.0), line_h);
                            let (bg, sign, sign_col, txt_col) = match line.kind {
                                preview::DiffKind::Added => (Some(ui.p.good.alpha(0.16)), "+", ui.p.good, ui.p.text.mix(ui.p.good, 0.30)),
                                preview::DiffKind::Removed => (Some(ui.p.bad.alpha(0.16)), "-", ui.p.bad, ui.p.text.mix(ui.p.bad, 0.30)),
                                preview::DiffKind::Context => (None, " ", ui.p.faint, ui.p.text.alpha(0.88)),
                            };
                            if let Some(bg_col) = bg {
                                ui.c.fill(row, 4.0, bg_col);
                            }
                            let mut rq = row;
                            let lno = line.left_no.map_or_else(String::new, |n| n.to_string());
                            let rno = line.right_no.map_or_else(String::new, |n| n.to_string());
                            ui.say_right(&lno, rq.cut_left(40.0), 11.5, 400, ui.p.faint);
                            rq.cut_left(4.0);
                            ui.say_right(&rno, rq.cut_left(40.0), 11.5, 400, ui.p.faint);
                            rq.cut_left(6.0);
                            ui.say_mid(sign, rq.cut_left(14.0), 12.5, 700, sign_col);
                            rq.cut_left(4.0);
                            ui.say(&line.text, rq, 12.5, 400, txt_col);
                        }
                        let mut sc = self.glance_scroll;
                        sc.run(ui, "glance_diff", a, total);
                        self.glance_scroll = sc;
                        ui.unclip();
                    }
                }
                ui.c.unlayer();
                if ui.i.press[0] && !r.contains(ui.i.mouse.0, ui.i.mouse.1) {
                    self.glance = None;
                }
            }
            GlanceTarget::Single(path) => {
                let is_pdf = ext_of(name_of(&path)) == "pdf";
                for k in keys {
                    let by = match k {
                        Key::Escape | Key::Space => {
                            return self.unglance(ui.i.now);
                        }
                        Key::Enter => {
                            self.glance = None;
                            self.pdf_glance = None;
                            return self.open(false, ui.i.now, &mut ui.out.cmds);
                        }
                        Key::PageDown => {
                            if is_pdf {
                                self.step_pdf_page(1);
                            } else {
                                self.glance_scroll.to += (size.1 - 180.0).max(120.0);
                            }
                            continue;
                        }
                        Key::PageUp => {
                            if is_pdf {
                                self.step_pdf_page(-1);
                            } else {
                                self.glance_scroll.to -= (size.1 - 180.0).max(120.0);
                            }
                            continue;
                        }
                        Key::Left | Key::Up => -1,
                        Key::Right | Key::Down => 1,
                        _ => continue,
                    };
                    let n = self.t().at.unwrap_or(0) as isize + by;
                    if n >= 0 && (n as usize) < self.t().shown.len() {
                        self.pick(n as usize, false, false);
                        self.bring(n as usize);
                        if let Some(p) = self.t().entry(n as usize).map(|e| e.path.clone()) {
                            // Without coming in again.
                            self.look_at(&p, ui.i.now - 1.0);
                        }
                        ui.out.moving = true;
                        return;
                    }
                }
                let Some(e) = self.t().all.iter().find(|e| e.path == path).cloned() else {
                    self.glance = None;
                    self.pdf_glance = None;
                    return;
                };
                let t = ui.since(at, 0.24);
                ui.c.fill(rect(0.0, 0.0, size.0, size.1), 0.0, Color::BLACK.alpha(0.45 * t));
                let whole = glance_box(size);
                // It grows out of the icon it belongs to, with the picture ahead of everything else.
                let from = self.glance_from.filter(|_| t < 1.0);
                let k = 0.94 + 0.06 * t;
                let r = from.map_or_else(|| whole.center(whole.w * k, whole.h * k), |f| between(f, whole, t));
                ui.c.layer(if from.is_some() { (t * 4.0).min(1.0) } else { t });
                ui.float(r, 22.0_f32.min(r.h * 0.2));
                if from.is_some() {
                    ui.clip(r);
                    ui.c.layer(((t - 0.4) / 0.6).max(0.0));
                }
                let r = if from.is_some() { whole } else { r };
                let plays = self.plays(&e);
                let (head, a, checksum_bar) = glance_parts(r, &e, plays);
                ui.say(&e.name, rect(head.x, head.y, head.w - 230.0, head.h), 14.5, 600, ui.p.text);
                ui.say_right(&if e.dir { e.kind.clone() } else { format!("{} · {}", bytes(e.size), when(e.modified, self.now)) }, rect(head.x, head.y, head.w - 40.0, head.h), 12.5, 400, ui.p.dim);
                if ui.icon_button("unglance", head.right_part(32.0), g::CLOSE, "", true) {
                    self.unglance(ui.i.now);
                }
                let ext = ext_of(&e.name);
                if e.online {
                    if from.is_none() {
                        self.draw_sign(ui, &e, glance_sign(a, &e), 1.0);
                    }
                    let line = a.center(a.w, 22.0).offset(0.0, 28.0);
                    ui.say_mid(tr("Stored online. It takes no room on this PC until you open it"), line, 13.0, 400, ui.p.dim);
                    let b = a.center(190.0, 34.0).offset(0.0, 66.0);
                    self.draw_fetch(ui, "gl_fetch", b, &e);
                } else if is_pdf {
                    self.draw_glance_pdf(ui, a, &e);
                } else if let Some(s) = self.texts.get(&path).cloned().flatten() {
                    if ext == "csv" {
                        self.draw_glance_csv(ui, a, &path, &s);
                    } else if is_highlighted_ext(&ext) {
                        self.draw_glance_code(ui, a, &path, &ext, &s);
                    } else {
                        ui.c.fill(a, 12.0, ui.p.well);
                        let inner = a.inset(18.0, 14.0);
                        let lines = wrap_lines(&s, (inner.w - 14.0).max(60.0), 13.0, ui);
                        let line_h = 19.0;
                        let total = lines.len() as f32 * line_h + 28.0;
                        ui.clip(a);
                        let first = ((self.glance_scroll.at - 14.0) / line_h).floor().max(0.0) as usize;
                        let vis = (a.h / line_h).ceil() as usize + 2;
                        for (idx, line) in lines.iter().enumerate().skip(first).take(vis) {
                            let ly = inner.y + idx as f32 * line_h - self.glance_scroll.at;
                            ui.say(line, rect(inner.x, ly, inner.w - 12.0, line_h), 13.0, 400, ui.p.text.alpha(0.92));
                        }
                        let mut sc = self.glance_scroll;
                        sc.run(ui, "glance", a, total);
                        self.glance_scroll = sc;
                        ui.unclip();
                    }
                } else if from.is_none() && !ui.i.film.as_ref().is_some_and(|f| f.path == e.path && f.size.0 > 0 && f.at > 0.0) {
                    // The film itself lies on top by then, and may have another shape than its icon.
                    self.draw_sign(ui, &e, glance_sign(a, &e), 1.0);
                }
                if plays {
                    self.draw_player(ui, a, &e, from.is_none() && t >= 1.0);
                }
                if let Some(cb) = checksum_bar {
                    self.draw_glance_checksums(ui, cb, &path);
                }
                if let Some(f) = from {
                    ui.c.unlayer();
                    // What is shown as text or pages has its icon make way for that.
                    let words = is_pdf || self.texts.get(&path).is_some_and(Option::is_some);
                    self.draw_sign(ui, &e, between(f, glance_sign(a, &e), t), if words { 1.0 - t } else { 1.0 });
                    ui.unclip();
                }
                ui.c.unlayer();
                if ui.i.press[0] && !r.contains(ui.i.mouse.0, ui.i.mouse.1) {
                    self.unglance(ui.i.now);
                }
            }
        }
    }
    /// The film itself is put on top of its picture by the window. Here are the buttons below it.
    fn draw_player(&mut self, ui: &mut Ui, a: Rect, e: &Entry, here: bool) {
        let film = self.film_of(e).unwrap_or_default();
        let now = ui.i.film.clone().filter(|f| f.path == e.path).unwrap_or_default();
        let (w, h) = if now.size.0 > 0 { (now.size.0, now.size.1) } else { (film.w, film.h) };
        let r = if is_film(&ext_of(&e.name)) { films::fit(glance_sign(a, e), w as f32, h as f32) } else { rect(a.cx(), a.cy(), 0.0, 0.0) };
        let len = if now.len > 0.0 { now.len } else { film.secs };
        let ended = now.ready && !now.playing && len > 0.0 && now.at >= len - 0.05;
        if ended && self.film_on && self.film_seek.is_none() {
            self.film_on = false;
        }
        let mut bar = rect(a.x + 6.0, a.bottom() + 8.0, a.w - 12.0, 36.0);
        if now.failed {
            ui.say_mid(tr("Windows can't play this file. Press Enter to open it in its app"), bar, 12.5, 400, ui.p.dim);
            return;
        }
        let toggle = |f: &mut Files| {
            f.film_on = !f.film_on;
            if ended && f.film_on {
                f.film_seek = Some(0.0);
            }
        };
        let (gl, tip) = if self.film_on { (g::PAUSE, tr("Pause (K)")) } else { (g::PLAY_ON, tr("Play (K)")) };
        if ui.icon_button("film_play", bar.cut_left(36.0).center(32.0, 32.0), gl, tip, true) {
            toggle(self);
        }
        let muted = self.kept.muted;
        if ui.icon_button("film_mute", bar.cut_right(36.0).center(32.0, 32.0), if muted { g::MUTE } else { g::SOUND }, if muted { tr("Sound on (M)") } else { tr("Sound off (M)") }, true) {
            self.kept.muted = !muted;
            self.save();
        }
        let at = self.film_seek.unwrap_or(now.at).min(len.max(0.0));
        bar.cut_left(4.0);
        ui.say(&films::clock(at), bar.cut_left(52.0), 12.0, 500, ui.p.text);
        ui.say_right(&films::clock(len), bar.cut_right(52.0), 12.0, 400, ui.p.dim);
        let track = bar.inset(8.0, 0.0);
        let i = id("film_track");
        let hit = ui.hit(i, track);
        ui.part(i, track, Part::Slider(if len > 0.0 { (at / len) as f32 } else { 0.0 }), || format!("{}, {} / {}", tr("Position"), films::clock(at), films::clock(len)));
        let thick = ui.go(nth(i, 1), if hit.over || hit.held { 6.0 } else { 4.0 }, 18.0);
        let line = rect(track.x, track.cy() - thick / 2.0, track.w, thick);
        ui.c.fill(line, thick / 2.0, ui.p.track);
        let k = if len > 0.0 { (at / len).clamp(0.0, 1.0) as f32 } else { 0.0 };
        ui.c.fill(rect(line.x, line.y, (line.w * k).max(thick), thick), thick / 2.0, ui.p.accent);
        if hit.over || hit.held {
            ui.c.circle(line.x + line.w * k, line.cy(), 6.5, ui.p.text);
        }
        self.film_seek = None;
        if (hit.held || hit.over && ui.i.press[0]) && len > 0.0 {
            self.film_seek = Some(((ui.i.mouse.0 - track.x) / track.w).clamp(0.0, 1.0) as f64 * len);
        }
        if let (Some(Poke::Value(v)), true) = (ui.poked(i), len > 0.0) {
            self.film_seek = Some(*v as f64 * len);
        }
        // As editing programs have it: J back, K stop and go, L on.
        for c in ui.i.text.chars() {
            match c.to_ascii_lowercase() {
                'k' => toggle(self),
                'j' => self.film_seek = Some((at - 5.0).max(0.0)),
                'l' if len > 0.0 => self.film_seek = Some((at + 5.0).min(len)),
                'm' => {
                    self.kept.muted ^= true;
                    self.save();
                }
                _ => {}
            }
        }
        if r.w > 0.0 && ui.hit(id("film"), r).click {
            toggle(self);
        }
        if here || now.ready {
            ui.out.film = Some(Screen { path: e.path.clone(), r, on: self.film_on, muted: self.kept.muted, seek: self.film_seek, seen: ui.live });
        }
        if now.playing && len > 0.0 {
            // As often as the line gets longer by a pixel, and not more often than anybody could see.
            ui.again(ui.i.now + (len / track.w.max(1.0) as f64).clamp(0.05, 0.5));
        }
    }
    /// Close the preview: it shrinks back into the file it belongs to, wherever that is by now.
    fn unglance(&mut self, now: f64) {
        self.pdf_glance = None;
        if let Some((GlanceTarget::Single(path), _)) = self.glance.take() {
            self.unglanced = Some((path, now));
        }
    }
    fn draw_unglance(&mut self, ui: &mut Ui, size: (f32, f32)) {
        let Some((path, at)) = self.unglanced.clone() else { return };
        let t = ui.since(at, 0.2);
        let e = self.t().all.iter().find(|e| e.path == path).cloned();
        let (Some(e), true) = (e, t < 1.0) else {
            self.unglanced = None;
            return;
        };
        ui.c.fill(rect(0.0, 0.0, size.0, size.1), 0.0, Color::BLACK.alpha(0.45 * (1.0 - t)));
        let whole = glance_box(size);
        let to = self.t().flow.sign(&path).filter(|_| self.t().query.is_empty() || !self.t().searching);
        let r = to.map_or_else(|| whole.center(whole.w * (1.0 - 0.05 * t), whole.h * (1.0 - 0.05 * t)), |to| between(whole, to, t));
        ui.c.layer(1.0 - t * t);
        ui.float(r, 22.0_f32.min(r.h * 0.2));
        if let Some(to) = to {
            let words = ext_of(&e.name) == "pdf" || self.texts.get(&path).is_some_and(Option::is_some);
            let (_, a, _) = glance_parts(whole, &e, self.plays(&e));
            self.draw_sign(ui, &e, between(glance_sign(a, &e), to, t), if words { t } else { 1.0 });
        }
        ui.c.unlayer();
    }
    fn step_pdf_page(&mut self, delta: i32) {
        let Some(pg) = &mut self.pdf_glance else { return };
        let next = if delta < 0 {
            pg.page.saturating_sub((-delta) as u32)
        } else if pg.total > 0 {
            (pg.page + delta as u32).min(pg.total.saturating_sub(1))
        } else {
            return;
        };
        if next != pg.page {
            pg.page = next;
            pg.loading = true;
            self.asks.push(Ask::PdfPage { path: pg.path.clone(), page: next });
        }
    }
    fn draw_glance_pdf(&mut self, ui: &mut Ui, mut a: Rect, e: &Entry) {
        let bar = a.cut_bottom(38.0);
        a.cut_bottom(6.0);
        ui.c.fill(a, 12.0, ui.p.well);
        let pg = self.pdf_glance.clone();
        match pg {
            Some(ref info) => {
                if let Some(ref pic) = info.picture {
                    let pad = a.inset(14.0, 12.0);
                    let s = (pad.w / pic.w.max(1) as f32).min(pad.h / pic.h.max(1) as f32);
                    let fit = pad.center(pic.w as f32 * s, pic.h as f32 * s);
                    ui.c.picture(pic, fit, 8.0, 1.0, false);
                    ui.c.stroke(fit, 8.0, 1.0, ui.p.line);
                } else if info.loading {
                    ui.say_mid(tr("Rendering PDF page…"), a, 13.0, 400, ui.p.dim);
                } else {
                    self.draw_sign(ui, e, a.center(180.0, 180.0), 1.0);
                }
                let mut crow = bar.center(bar.w.min(340.0), 32.0);
                let can_prev = info.page > 0;
                let can_next = info.total > 0 && info.page + 1 < info.total;
                if ui.button("pdf_prev", crow.cut_left(82.0), tr("Prev"), false, can_prev) {
                    self.step_pdf_page(-1);
                }
                if ui.button("pdf_next", crow.cut_right(82.0), tr("Next"), false, can_next) {
                    self.step_pdf_page(1);
                }
                let label = if info.total > 0 {
                    trf!("Page {} / {}", info.page + 1, info.total)
                } else if info.loading {
                    tr("Loading PDF…").into()
                } else {
                    tr("PDF preview unavailable").into()
                };
                ui.say_mid(&label, crow, 12.5, 600, ui.p.text);
            }
            None => {
                self.draw_sign(ui, e, a.center(180.0, 180.0), 1.0);
            }
        }
    }
    fn draw_glance_code(&mut self, ui: &mut Ui, a: Rect, path: &str, ext: &str, text: &str) {
        if self.glance_code.as_ref().is_none_or(|(k, _)| k != path) {
            let hl_ext = if ext == "hpp" { "cpp" } else { ext };
            let lines = preview::highlight_code(hl_ext, text, 1500);
            self.glance_code = Some((path.to_string(), lines));
        }
        let lines = self.glance_code.as_ref().map(|(_, l)| l.clone()).unwrap_or_default();
        ui.c.fill(a, 12.0, ui.p.well);
        let inner = a.inset(12.0, 12.0);
        let line_h = 19.5;
        let gutter_w = 48.0;
        let total = lines.len() as f32 * line_h + 24.0;
        ui.clip(a);
        ui.c.fill(rect(inner.x + gutter_w - 6.0, a.y + 8.0, 1.0, (a.h - 16.0).max(0.0)), 0.0, ui.p.line.alpha(0.55));
        let first = ((self.glance_scroll.at - 12.0) / line_h).floor().max(0.0) as usize;
        let vis = (a.h / line_h).ceil() as usize + 2;
        let max_x = inner.right() - 14.0;
        for (idx, spans) in lines.iter().enumerate().skip(first).take(vis) {
            let ly = inner.y + idx as f32 * line_h - self.glance_scroll.at;
            ui.say_right(&(idx + 1).to_string(), rect(inner.x, ly, gutter_w - 14.0, line_h), 11.5, 400, ui.p.faint);
            let mut cx = inner.x + gutter_w;
            for span in spans {
                if cx >= max_x {
                    break;
                }
                let (col, weight, fsize) = token_style(span.kind, ui.p);
                let sw = ui.width(&span.text, fsize, weight);
                let avail = (max_x - cx).max(0.0);
                ui.say(&span.text, rect(cx, ly, avail, line_h), fsize, weight, col);
                cx += sw;
            }
        }
        let mut sc = self.glance_scroll;
        sc.run(ui, "glance_code", a, total);
        self.glance_scroll = sc;
        ui.unclip();
    }
    fn draw_glance_csv(&mut self, ui: &mut Ui, a: Rect, path: &str, text: &str) {
        if self.glance_csv.as_ref().is_none_or(|(k, _)| k != path) {
            let rows = preview::parse_csv_rows(text, 400, 24);
            self.glance_csv = Some((path.to_string(), rows));
        }
        let rows = self.glance_csv.as_ref().map(|(_, r)| r.clone()).unwrap_or_default();
        ui.c.fill(a, 12.0, ui.p.well);
        if rows.is_empty() {
            ui.say_mid(tr("Empty CSV file"), a, 13.0, 400, ui.p.dim);
            return;
        }
        let num_cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
        let mut inner = a.inset(10.0, 8.0);
        let avail_w = (inner.w - 14.0).max(60.0);
        let mut col_w = vec![68.0f32; num_cols];
        for row in rows.iter().take(40) {
            for (ci, cell) in row.iter().enumerate().take(num_cols) {
                let w = (ui.width(cell, 12.0, 500) + 18.0).clamp(64.0, 240.0);
                col_w[ci] = col_w[ci].max(w);
            }
        }
        let sum_w: f32 = col_w.iter().sum::<f32>().max(1.0);
        let scale_w = avail_w / sum_w;
        for w in &mut col_w {
            *w = (*w * scale_w).max(36.0);
        }
        // Header row (row 0)
        let hdr = inner.cut_top(28.0);
        ui.c.fill(hdr, 6.0, ui.p.card);
        let mut hx = hdr.x;
        for (ci, w) in col_w.iter().enumerate() {
            let cell_r = rect(hx, hdr.y, (*w).min((hdr.right() - hx).max(0.0)), hdr.h);
            if let Some(val) = rows[0].get(ci) {
                ui.say(val, cell_r.inset(6.0, 0.0), 12.0, 600, ui.p.text);
            }
            if ci > 0 && hx < hdr.right() {
                ui.c.fill(rect(hx, hdr.y + 4.0, 1.0, hdr.h - 8.0), 0.0, ui.p.line.alpha(0.55));
            }
            hx += *w;
        }
        ui.c.fill(rect(hdr.x, hdr.bottom() - 1.0, hdr.w, 1.0), 0.0, ui.p.line);
        // Body rows
        let body = inner;
        let row_h = 24.0;
        let data = &rows[1..];
        let total = data.len() as f32 * row_h + 10.0;
        ui.clip(body);
        let first = (self.glance_scroll.at / row_h).floor().max(0.0) as usize;
        let vis = (body.h / row_h).ceil() as usize + 2;
        for (idx, row) in data.iter().enumerate().skip(first).take(vis) {
            let ry = body.y + idx as f32 * row_h - self.glance_scroll.at;
            let row_r = rect(body.x, ry, avail_w, row_h);
            if idx % 2 == 1 {
                ui.c.fill(row_r, 4.0, ui.p.glow.alpha(ui.p.glow.a * 0.7));
            }
            let mut cx = row_r.x;
            for (ci, w) in col_w.iter().enumerate() {
                let cell_r = rect(cx, ry, (*w).min((row_r.right() - cx).max(0.0)), row_h);
                if let Some(val) = row.get(ci) {
                    ui.say(val, cell_r.inset(6.0, 0.0), 12.0, 400, ui.p.text.alpha(0.9));
                }
                if ci > 0 && cx < row_r.right() {
                    ui.c.fill(rect(cx, ry + 3.0, 1.0, row_h - 6.0), 0.0, ui.p.line.alpha(0.35));
                }
                cx += *w;
            }
        }
        let mut sc = self.glance_scroll;
        sc.run(ui, "glance_csv", body, total);
        self.glance_scroll = sc;
        ui.unclip();
    }
    fn draw_checksums_block(&mut self, ui: &mut Ui, mut a: Rect, path: &str) {
        ui.c.fill(rect(a.x, a.y, a.w, 1.0), 0.0, ui.p.line);
        a.cut_top(8.0);
        let head = a.cut_top(26.0);
        ui.say(tr("Checksums"), rect(head.x, head.y, 110.0, head.h), 12.0, 600, ui.p.dim);
        let pending = self.checksum_pending.contains(path);
        let computed = self.checksums.get(path).cloned();
        if let Some((sha256, sha512)) = computed {
            if ui.icon_button("cs_re", head.right_part(24.0), g::REFRESH, tr("Recompute checksums"), true) {
                self.checksums.remove(path);
                self.request_checksums(path);
            }
            a.cut_top(4.0);
            for (label, val, btn_id) in [("SHA-256", &sha256, "cs_cp256"), ("SHA-512", &sha512, "cs_cp512")] {
                if a.h < 36.0 {
                    break;
                }
                let row = a.cut_top(18.0);
                ui.say(label, rect(row.x, row.y, 80.0, row.h), 11.0, 600, ui.p.faint);
                if ui.icon_button(btn_id, rect(row.right() - 22.0, row.y - 2.0, 22.0, 22.0), g::COPY, tr("Copy"), true) {
                    self.asks.push(Ask::Say(val.clone()));
                }
                let short = if val.len() > 22 { format!("{}…{}", &val[..10], &val[val.len() - 8..]) } else { val.clone() };
                ui.say(&short, a.cut_top(18.0), 11.5, 400, ui.p.text);
                a.cut_top(4.0);
            }
            if a.h >= 54.0 {
                let fbox = a.cut_top(30.0);
                ui.c.fill(fbox, 8.0, ui.p.well);
                ui.c.stroke(fbox, 8.0, 1.0, ui.p.line);
                ui.field(id(COMPARE_HASH), fbox.inset(8.0, 0.0), tr("Compare hash…"), 11.5);
                let cmp = ui.typed(id(COMPARE_HASH)).trim().to_ascii_lowercase();
                if !cmp.is_empty() {
                    let (msg, col) = if !sha256.is_empty() && cmp == sha256.to_ascii_lowercase() {
                        (tr("Matches SHA-256"), ui.p.good)
                    } else if !sha512.is_empty() && cmp == sha512.to_ascii_lowercase() {
                        (tr("Matches SHA-512"), ui.p.good)
                    } else {
                        (tr("Mismatch"), ui.p.bad)
                    };
                    a.cut_top(4.0);
                    ui.say(msg, a.cut_top(18.0), 11.5, 600, col);
                }
            }
        } else if pending {
            ui.say(tr("Computing…"), a.cut_top(22.0), 12.0, 400, ui.p.faint);
        } else if ui.button("cs_go", a.cut_top(30.0), tr("Compute SHA-256 / 512"), false, true) {
            self.request_checksums(path);
        }
    }
    fn draw_glance_checksums(&mut self, ui: &mut Ui, r: Rect, path: &str) {
        ui.c.fill(r, 12.0, ui.p.well);
        ui.top_sheen(r, 12.0);
        let mut a = r.inset(14.0, 8.0);
        let pending = self.checksum_pending.contains(path);
        if let Some((sha256, sha512)) = self.checksums.get(path).cloned() {
            let mut top = a.cut_top(26.0);
            if ui.button("gl_cp512", top.cut_right(94.0), tr("Copy 512"), false, !sha512.is_empty()) {
                self.asks.push(Ask::Say(sha512.clone()));
            }
            top.cut_right(6.0);
            if ui.button("gl_cp256", top.cut_right(94.0), tr("Copy 256"), false, !sha256.is_empty()) {
                self.asks.push(Ask::Say(sha256.clone()));
            }
            top.cut_right(8.0);
            ui.say(&format!("SHA-256: {sha256}"), top, 11.5, 400, ui.p.text);
            a.cut_top(6.0);
            let mut bot = a.cut_top(28.0);
            let cmp = ui.typed(id(COMPARE_HASH)).trim().to_ascii_lowercase();
            let badge_w = if cmp.is_empty() { 0.0 } else { 130.0 };
            if badge_w > 0.0 {
                let b = bot.cut_right(badge_w);
                let (msg, col) = if !sha256.is_empty() && cmp == sha256.to_ascii_lowercase() {
                    (tr("Matches SHA-256"), ui.p.good)
                } else if !sha512.is_empty() && cmp == sha512.to_ascii_lowercase() {
                    (tr("Matches SHA-512"), ui.p.good)
                } else {
                    (tr("Mismatch"), ui.p.bad)
                };
                ui.say_right(msg, b, 12.0, 600, col);
                bot.cut_right(8.0);
            }
            ui.c.fill(bot, 8.0, ui.p.card);
            ui.field(id(COMPARE_HASH), bot.inset(10.0, 0.0), tr("Paste hash to compare…"), 12.0);
        } else {
            let mut row = a.center(a.w, 32.0);
            ui.say(if pending { tr("Computing SHA-256 & SHA-512…") } else { tr("File integrity checksums") }, rect(row.x, row.y, row.w - 170.0, row.h), 12.5, 400, ui.p.dim);
            if !pending && ui.button("gl_cs", row.cut_right(160.0), tr("Compute checksums"), false, true) {
                self.request_checksums(path);
            }
        }
    }
    fn draw_folder_sizes(&mut self, ui: &mut Ui, r: Rect) {
        let Some(dir) = self.t().place.path().map(str::to_string) else { return };
        let box_r = r.inset(8.0, 4.0);
        ui.c.fill(box_r, 12.0, ui.p.well);
        ui.c.stroke(box_r, 12.0, 1.0, ui.p.line);
        ui.top_sheen(box_r, 12.0);
        let mut a = box_r.inset(12.0, 8.0);
        let mut head = a.cut_top(26.0);
        ui.say(tr("Storage lens"), rect(head.x, head.y, 110.0, head.h), 12.5, 600, ui.p.text);
        if ui.icon_button("sizes_close", head.cut_right(26.0), g::CLOSE, tr("Close"), true) {
            self.show_sizes = None;
            if self.size_scanning.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(&dir)) {
                self.size_scanning = None;
            }
            return;
        }
        if ui.icon_button("sizes_refresh", head.cut_right(28.0), g::REFRESH, tr("Rescan"), true) {
            self.size_scanning = Some(dir.clone());
            self.asks.push(Ask::FolderSizes(dir.clone()));
        }
        head.cut_right(6.0);
        if ui.button("sizes_list_mode", head.cut_right(54.0), tr("List"), !self.sizes_treemap, true) {
            self.sizes_treemap = false;
        }
        head.cut_right(4.0);
        if ui.button("sizes_tree_mode", head.cut_right(72.0), tr("Treemap"), self.sizes_treemap, true) {
            self.sizes_treemap = true;
        }
        if self.wish.is_none() && head.w > 220.0 {
            head.cut_right(6.0);
            if ui.button("sizes_dups", head.cut_right(84.0), tr("Duplicates"), false, true) {
                self.act(Do::FindDuplicates, ui);
            }
        }
        let scanning = self.size_scanning.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(&dir));
        let key = dir.to_lowercase();
        let entries = self.folder_sizes.get(&key).cloned().unwrap_or_default();
        // Build unified SpaceItem list (measured subfolders + immediate files in current directory).
        let mut space_items: Vec<space::SpaceItem> = Vec::new();
        let mut seen_names: HashSet<String> = HashSet::new();
        for (name, sz) in &entries {
            let leaf = name_of(name).to_string();
            let target_path = if name.contains('\\') || name.contains('/') { name.clone() } else { join(&dir, name) };
            let is_dir = self.t().all.iter().find(|e| e.path.eq_ignore_ascii_case(&target_path) || e.name.eq_ignore_ascii_case(&leaf)).is_none_or(|e| e.dir);
            let bucket = if is_dir { space::FileBucket::Other } else { space::bucket_of(&ext_of(&leaf)) };
            seen_names.insert(leaf.to_lowercase());
            space_items.push(space::SpaceItem { name: leaf, path: target_path, size: *sz, dir: is_dir, bucket });
        }
        for e in &self.t().all {
            if !e.dir && e.size > 0 && seen_names.insert(e.name.to_lowercase()) {
                space_items.push(space::SpaceItem { name: e.name.clone(), path: e.path.clone(), size: e.size, dir: false, bucket: space::bucket_of(&ext_of(&e.name)) });
            }
        }
        let total_bytes: u64 = space_items.iter().map(|it| it.size).sum();
        if total_bytes > 0 && head.w > 190.0 {
            ui.say_right(&trf!("Total: {}", bytes(total_bytes)), rect(head.x + 112.0, head.y, (head.w - 118.0).max(20.0), head.h), 11.5, 400, ui.p.dim);
        }
        a.cut_top(4.0);
        ui.clip(a);
        if scanning && space_items.is_empty() {
            ui.say_mid(tr("Scanning folder sizes…"), a, 12.5, 400, ui.p.dim);
        } else if space_items.is_empty() {
            ui.say_mid(tr("No items measured"), a, 12.5, 400, ui.p.faint);
        } else if self.sizes_treemap {
            let tiles = space::squarify(&space_items, a);
            let mut nav: Option<String> = None;
            let mut select_file: Option<String> = None;
            for tile in &tiles {
                let Some(item) = space_items.get(tile.item_idx) else { continue };
                if tile.rect.w < 3.0 || tile.rect.h < 3.0 {
                    continue;
                }
                let tr = tile.rect.inset(1.5, 1.5);
                if tr.w <= 0.0 || tr.h <= 0.0 {
                    continue;
                }
                let tid = nth(id("tm_tile"), tile.item_idx);
                let h = ui.hit(tid, tr);
                ui.part(tid, tr, Part::Button, || format!("{}, {}", item.name, bytes(item.size)));
                let ov = ui.go(nth(tid, 1), h.over as u8 as f32, 22.0);
                let base = if item.dir { ui.p.accent } else { bucket_color(item.bucket) };
                let fill_a = if ui.p.dark { 0.30 + 0.20 * ov } else { 0.24 + 0.20 * ov };
                ui.c.fill(tr, 6.0, base.alpha(fill_a));
                ui.c.stroke(tr, 6.0, 1.0, base.alpha(0.55 + 0.35 * ov));
                if tr.h > 14.0 && tr.w > 18.0 {
                    ui.top_sheen(tr, 6.0);
                }
                let pct = if total_bytes > 0 { (item.size as f64 / total_bytes as f64) * 100.0 } else { 0.0 };
                if tr.w >= 46.0 && tr.h >= 22.0 {
                    let pad = tr.inset(6.0, 4.0);
                    if tr.h >= 40.0 {
                        ui.say(&item.name, rect(pad.x, pad.y, pad.w, 16.0), 11.5, 600, ui.p.text);
                        ui.say(&format!("{} ({pct:.0}%)", bytes(item.size)), rect(pad.x, pad.y + 16.0, pad.w, 14.0), 10.5, 400, ui.p.dim);
                    } else {
                        ui.say(&item.name, pad, 11.0, 600, ui.p.text);
                    }
                }
                ui.tip(tid, tr, h.over, &format!("{} — {} ({pct:.1}%)", item.name, bytes(item.size)));
                if h.click {
                    if item.dir {
                        nav = Some(item.path.clone());
                    } else {
                        select_file = Some(item.path.clone());
                    }
                }
            }
            if let Some(p) = nav {
                self.go(Place::Folder(p), ui.i.now);
            } else if let Some(fp) = select_file {
                if let Some(idx) = self.t().shown.iter().position(|&i| self.t().all[i].path.eq_ignore_ascii_case(&fp)) {
                    self.pick(idx, false, false);
                    self.bring(idx);
                }
            }
        } else {
            let max_sz = entries.iter().map(|(_, s)| *s).max().unwrap_or(1).max(1);
            const SH: f32 = 26.0;
            let total_h = entries.len() as f32 * SH + 4.0;
            let at = self.sizes_scroll.at;
            let mut nav: Option<String> = None;
            let list_total: u64 = entries.iter().map(|(_, s)| *s).sum();
            for (idx, (name, sz)) in entries.iter().enumerate() {
                let row = rect(a.x, a.y + idx as f32 * SH - at, a.w - 14.0, SH).inset(0.0, 2.0);
                if row.bottom() < a.y || row.y > a.bottom() {
                    continue;
                }
                let hit_id = nth(id("sz_row"), idx);
                let h = ui.hit(hit_id, row);
                ui.part(hit_id, row, Part::Button, || format!("{name}, {}", bytes(*sz)));
                ui.glow(hit_id, row, 7.0, h, false);
                let frac = (*sz as f32 / max_sz as f32).clamp(0.0, 1.0);
                let pct_share = if list_total > 0 { (*sz as f64 / list_total as f64) * 100.0 } else { 0.0 };
                let bar_area = rect(row.x + 150.0, row.cy() - 4.0, (row.w - 280.0).max(40.0), 8.0);
                ui.c.fill(bar_area, 4.0, ui.p.track);
                ui.c.fill(rect(bar_area.x, bar_area.y, (bar_area.w * frac).max(3.0), 8.0), 4.0, ui.p.accent.alpha(0.85));
                ui.say(name_of(name), rect(row.x + 6.0, row.y, 138.0, row.h), 12.0, 500, ui.p.text);
                ui.say_right(&format!("{} ({pct_share:.0}%)", bytes(*sz)), rect(row.right() - 122.0, row.y, 116.0, row.h), 11.5, 400, ui.p.dim);
                if h.click {
                    let target_path = if name.contains('\\') || name.contains('/') { name.clone() } else { join(&dir, name) };
                    if self.t().all.iter().any(|e| e.dir && (e.path.eq_ignore_ascii_case(&target_path) || e.name.eq_ignore_ascii_case(name))) {
                        nav = Some(target_path);
                    }
                }
            }
            let mut sc = self.sizes_scroll;
            sc.run(ui, "sizes_scroll", a, total_h);
            self.sizes_scroll = sc;
            if let Some(p) = nav {
                self.go(Place::Folder(p), ui.i.now);
            }
        }
        ui.unclip();
    }
    fn draw_batch_rename(&mut self, ui: &mut Ui, size: (f32, f32)) {
        let Some(mut modal) = self.batch_rename.clone() else { return };
        if modal.born < 0.0 {
            modal.born = ui.i.now;
        }
        let br_fields = [BR_FIND, BR_REPLACE, BR_PREFIX, BR_SUFFIX, BR_PATTERN];
        for fk in br_fields {
            let fid = id(fk);
            if let Some(b) = self.mem.boxes.remove(&fid) {
                ui.m.boxes.insert(fid, b);
            }
            if self.mem.focus == Some(fid) {
                self.mem.focus = None;
                ui.m.focus = Some(fid);
            }
        }
        for k in &ui.i.keys {
            match k {
                Key::Escape => {
                    self.batch_rename = None;
                    ui.m.focus = None;
                    return;
                }
                Key::Tab => {
                    let cur = br_fields.iter().position(|f| ui.m.focus == Some(id(f))).unwrap_or(0);
                    let next = if ui.i.shift { (cur + br_fields.len() - 1) % br_fields.len() } else { (cur + 1) % br_fields.len() };
                    ui.m.focus = Some(id(br_fields[next]));
                }
                _ => {}
            }
        }
        let t = ui.since(modal.born, 0.2);
        ui.c.fill(rect(0.0, 0.0, size.0, size.1), 0.0, Color::BLACK.alpha(0.42 * t));
        let (w, h) = ((size.0 - 40.0).min(680.0), (size.1 - 40.0).min(540.0));
        let r = rect((size.0 - w) / 2.0, (size.1 - h) / 2.0 + (1.0 - t) * 12.0, w, h);
        ui.c.layer(t);
        ui.float(r, 20.0);
        let mut a = r.inset(22.0, 18.0);
        let head = a.cut_top(30.0);
        ui.say(&trf!("Batch rename ({} items)", modal.names.len()), rect(head.x, head.y, head.w - 36.0, head.h), 16.0, 600, ui.p.text);
        let mut close = false;
        if ui.icon_button("br_close", head.right_part(28.0), g::CLOSE, tr("Close"), true) {
            close = true;
        }
        a.cut_top(8.0);
        // Row 1: Find & Replace
        let row1 = a.cut_top(32.0);
        let half = (row1.w - 10.0) * 0.5;
        for (fid, hint, xr) in [(BR_FIND, tr("Find in name…"), rect(row1.x, row1.y, half, row1.h)), (BR_REPLACE, tr("Replace with…"), rect(row1.x + half + 10.0, row1.y, half, row1.h))] {
            ui.c.fill(xr, 9.0, ui.p.well);
            ui.c.stroke(xr, 9.0, 1.0, ui.p.line);
            ui.field(id(fid), xr.inset(10.0, 0.0), hint, 12.5);
        }
        a.cut_top(8.0);
        // Row 2: Prefix & Suffix
        let row2 = a.cut_top(32.0);
        for (fid, hint, xr) in [(BR_PREFIX, tr("Prefix…"), rect(row2.x, row2.y, half, row2.h)), (BR_SUFFIX, tr("Suffix…"), rect(row2.x + half + 10.0, row2.y, half, row2.h))] {
            ui.c.fill(xr, 9.0, ui.p.well);
            ui.c.stroke(xr, 9.0, 1.0, ui.p.line);
            ui.field(id(fid), xr.inset(10.0, 0.0), hint, 12.5);
        }
        a.cut_top(8.0);
        // Row 3: Pattern ({n}, {name}, {ext}) + Case + Start/Pad
        let mut row3 = a.cut_top(32.0);
        let case_label = match modal.spec.case {
            CaseTransform::Keep => tr("Case: Keep"),
            CaseTransform::Lower => tr("Case: lower"),
            CaseTransform::Upper => tr("Case: UPPER"),
            CaseTransform::Title => tr("Case: Title"),
        };
        if ui.button("br_case", row3.cut_right(110.0), case_label, false, true) {
            modal.spec.case = match modal.spec.case {
                CaseTransform::Keep => CaseTransform::Lower,
                CaseTransform::Lower => CaseTransform::Upper,
                CaseTransform::Upper => CaseTransform::Title,
                CaseTransform::Title => CaseTransform::Keep,
            };
        }
        row3.cut_right(8.0);
        if ui.button("br_pad", row3.cut_right(76.0), &trf!("Pad: {}", modal.spec.pad_width), false, true) {
            modal.spec.pad_width = (modal.spec.pad_width % 4) + 1;
        }
        row3.cut_right(8.0);
        if ui.button("br_start", row3.cut_right(78.0), &trf!("Start: {}", modal.spec.start_index), false, true) {
            modal.spec.start_index = if modal.spec.start_index == 1 { 0 } else { 1 };
        }
        row3.cut_right(8.0);
        ui.c.fill(row3, 9.0, ui.p.well);
        ui.c.stroke(row3, 9.0, 1.0, ui.p.line);
        ui.field(id(BR_PATTERN), row3.inset(10.0, 0.0), tr("Pattern ({n}, {name}, {ext})…"), 12.5);

        modal.spec.find = ui.typed(id(BR_FIND)).to_string();
        modal.spec.replace = ui.typed(id(BR_REPLACE)).to_string();
        modal.spec.prefix = ui.typed(id(BR_PREFIX)).to_string();
        modal.spec.suffix = ui.typed(id(BR_SUFFIX)).to_string();
        modal.spec.pattern = ui.typed(id(BR_PATTERN)).to_string();

        let name_refs: Vec<&str> = modal.names.iter().map(String::as_str).collect();
        let existing_refs: Vec<&str> = modal.other_existing.iter().map(String::as_str).collect();
        let previews: Vec<RenamePreview> = preview_batch_with_existing(&name_refs, &existing_refs, &modal.spec);
        let collided = has_collisions(&previews);
        let any_changed = previews.iter().any(|p| p.renamed != p.original);

        a.cut_top(10.0);
        let mut foot = a.cut_bottom(36.0);
        a.cut_bottom(10.0);
        let apply = ui.button("br_apply", foot.cut_right(112.0), tr("Apply"), true, !collided && any_changed);
        foot.cut_right(8.0);
        if ui.button("br_cancel", foot.cut_right(88.0), tr("Cancel"), false, true) {
            close = true;
        }
        if collided {
            ui.say(tr("Collision or invalid filename detected"), foot, 12.0, 600, ui.p.bad);
        } else {
            ui.say(tr("Tokens: {n} number, {name} stem, {ext} extension"), foot, 11.5, 400, ui.p.faint);
        }

        ui.c.fill(a, 10.0, ui.p.well);
        ui.clip(a);
        const PRH: f32 = 28.0;
        let total = previews.len() as f32 * PRH + 8.0;
        let at = modal.scroll.at;
        let pw = ((a.w - 44.0) * 0.45).max(80.0);
        for (idx, pv) in previews.iter().enumerate() {
            let row = rect(a.x + 10.0, a.y + 4.0 + idx as f32 * PRH - at, a.w - 28.0, PRH);
            if row.bottom() < a.y || row.y > a.bottom() {
                continue;
            }
            ui.say(&pv.original, rect(row.x, row.y, pw, row.h), 12.0, 400, ui.p.dim);
            ui.c.icon(g::RIGHT, rect(row.x + pw + 4.0, row.y, 16.0, row.h), 9.0, ui.p.faint);
            let bad = pv.collision || !pv.valid;
            let col = if bad {
                ui.p.bad
            } else if pv.renamed != pv.original {
                ui.p.text
            } else {
                ui.p.faint
            };
            ui.say(&pv.renamed, rect(row.x + pw + 24.0, row.y, pw, row.h), 12.0, if bad { 600 } else { 400 }, col);
        }
        modal.scroll.run(ui, "br_scroll", a, total);
        ui.unclip();
        ui.c.unlayer();

        if apply {
            let pairs: Vec<(String, String)> = modal.paths.iter().zip(previews.iter()).filter(|(_, pv)| pv.renamed != pv.original).map(|(p, pv)| (p.clone(), pv.renamed.clone())).collect();
            if !pairs.is_empty() {
                self.cut_paste = false;
                self.emit_op(Op::RenameBatch { pairs }, OpMode::Normal { cut_paste: false }, tr("Renaming…"), ui.i.now);
            }
            self.batch_rename = None;
            ui.m.focus = None;
        } else if close || (ui.i.press[0] && !r.contains(ui.i.mouse.0, ui.i.mouse.1)) {
            self.batch_rename = None;
            ui.m.focus = None;
        } else {
            self.batch_rename = Some(modal);
        }
    }
    fn draw_lockers(&mut self, ui: &mut Ui, size: (f32, f32)) {
        let Some(mut modal) = self.locker_modal.clone() else { return };
        for k in &ui.i.keys {
            if *k == Key::Escape {
                self.locker_modal = None;
                return;
            }
        }
        let t = ui.since(modal.born, 0.2);
        ui.c.fill(rect(0.0, 0.0, size.0, size.1), 0.0, Color::BLACK.alpha(0.42 * t));
        let (w, h) = ((size.0 - 40.0).min(560.0), (size.1 - 40.0).min(380.0));
        let r = rect((size.0 - w) / 2.0, (size.1 - h) / 2.0 + (1.0 - t) * 12.0, w, h);
        ui.c.layer(t);
        ui.float(r, 20.0);
        let mut a = r.inset(22.0, 18.0);
        let head = a.cut_top(28.0);
        ui.say(tr("File in use"), rect(head.x, head.y, head.w - 34.0, head.h), 16.0, 600, ui.p.text);
        let mut close = false;
        if ui.icon_button("lk_close", head.right_part(28.0), g::CLOSE, tr("Close"), true) {
            close = true;
        }
        a.cut_top(4.0);
        ui.say(&modal.path, a.cut_top(20.0), 12.0, 400, ui.p.dim);
        a.cut_top(10.0);
        let mut foot = a.cut_bottom(34.0);
        a.cut_bottom(10.0);
        if ui.button("lk_ok", foot.cut_right(88.0), tr("Close"), false, true) {
            close = true;
        }
        foot.cut_right(8.0);
        if ui.button("lk_recheck", foot.cut_right(96.0), tr("Re-check"), false, true) {
            self.asks.push(Ask::Lockers(modal.path.clone()));
        }
        foot.cut_right(8.0);
        if ui.button("lk_tm", foot.cut_right(148.0), tr("Find in Task Manager"), true, true) {
            self.asks.push(Ask::OpenTasksLock(modal.path.clone()));
            close = true;
        }
        ui.c.fill(a, 10.0, ui.p.well);
        ui.clip(a);
        if modal.lockers.is_empty() {
            ui.say_mid(tr("No locking process found (handle may be held by the kernel or already released)"), a.inset(12.0, 0.0), 12.5, 400, ui.p.dim);
        } else {
            const LH: f32 = 52.0;
            let total = modal.lockers.len() as f32 * LH + 8.0;
            let at = modal.scroll.at;
            for (idx, lk) in modal.lockers.iter().enumerate() {
                let row = rect(a.x + 6.0, a.y + 4.0 + idx as f32 * LH - at, a.w - 22.0, LH).inset(0.0, 2.0);
                if row.bottom() < a.y || row.y > a.bottom() {
                    continue;
                }
                let mut q = row.inset(10.0, 0.0);
                let end_r = q.cut_right(96.0).center(96.0, 28.0);
                q.cut_right(8.0);
                let title = if lk.kind.is_empty() { format!("{} (PID {})", lk.name, lk.pid) } else { format!("{} (PID {} · {})", lk.name, lk.pid, lk.kind) };
                ui.say(&title, rect(q.x, row.y + 6.0, q.w, 19.0), 13.0, 600, ui.p.text);
                ui.say(&lk.exe, rect(q.x, row.y + 25.0, q.w, 17.0), 11.5, 400, ui.p.faint);
                let can_end = !lk.vital && lk.pid > 4;
                if ui.button(&format!("lk_end_{idx}"), end_r, if can_end { tr("End process") } else { tr("Critical") }, false, can_end) {
                    self.asks.push(Ask::EndLocker(lk.pid));
                    self.asks.push(Ask::Lockers(modal.path.clone()));
                }
            }
            modal.scroll.run(ui, "lk_scroll", a, total);
        }
        ui.unclip();
        ui.c.unlayer();
        if close || (ui.i.press[0] && !r.contains(ui.i.mouse.0, ui.i.mouse.1)) {
            self.locker_modal = None;
        } else {
            self.locker_modal = Some(modal);
        }
    }
    /// What there is to know before a disk is formatted. Windows does it, in its own window, and asks once more.
    fn draw_format(&mut self, ui: &mut Ui, size: (f32, f32)) {
        let Some(m) = self.format_modal.clone() else { return };
        if ui.i.keys.contains(&Key::Escape) {
            self.format_modal = None;
            return;
        }
        let d = &m.drive;
        let users = m.users.clone().unwrap_or_default();
        let stop = match d.needed {
            Some(Needed::Windows) => Some(tr("Windows runs from this drive.")),
            Some(Needed::User) => Some(tr("Your own folder is on this drive, and Windows needs it while you are signed in.")),
            Some(Needed::Us) => Some(tr("Sheen runs from this drive. Move sheen.exe to another drive and start it from there first.")),
            None if users.pages => {
                Some(tr("Windows keeps its page file here, the part of its memory that is on a disk, so it cannot let go of this drive. Move the page file to another drive and restart the PC first."))
            }
            None => None,
        };
        let who =
            if stop.is_none() && !users.programs.is_empty() { trf!("In use by: {}. Close that first, or Windows may refuse to format the drive.", users.programs.join(", ")) } else { String::new() };
        let t = ui.since(m.born, 0.2);
        ui.c.fill(rect(0.0, 0.0, size.0, size.1), 0.0, Color::BLACK.alpha(0.42 * t));
        let w = (size.0 - 40.0).min(500.0);
        // `wrap_lines` measures thin letters, and the thicker ones are a little wider.
        let room = |weight: u16| if weight > 400 { (w - 48.0) / 1.07 } else { w - 48.0 };
        let loss = if d.blank {
            tr("Windows cannot read this drive. It may be new or damaged, or come from another system. If it may hold files that you need, do not format it.")
        } else {
            tr("Everything on this drive will be erased, and Ctrl+Z cannot bring it back.")
        };
        let next = tr("The format window of Windows opens next. Nothing is erased before you press Start there and confirm.");
        let parts: Vec<(&str, u16, Color)> = match stop {
            Some(s) => vec![(s, 400, ui.p.text)],
            None => [(loss, 600, ui.p.bad), (who.as_str(), 500, ui.p.warn), (next, 400, ui.p.dim)].into_iter().filter(|p| !p.0.is_empty()).collect(),
        };
        let h = 18.0 + 28.0 + 10.0 + 62.0 + parts.iter().map(|p| 12.0 + wrap_lines(p.0, room(p.1), 13.0, ui).len() as f32 * 19.0).sum::<f32>() + 20.0 + 34.0 + 18.0;
        let r = rect((size.0 - w) / 2.0, ((size.1 - h) / 2.0).max(8.0) + (1.0 - t) * 12.0, w, h);
        ui.c.layer(t);
        ui.float(r, 20.0);
        let mut a = r.inset(24.0, 18.0);
        let title = if stop.is_some() { trf!("Cannot format {}", d.name) } else { trf!("Format {}?", d.name) };
        ui.say(&title, a.cut_top(28.0), 16.0, 600, ui.p.text);
        a.cut_top(10.0);
        // Which one it is, in more than its letter.
        let card = a.cut_top(62.0);
        ui.c.fill(card, 14.0, ui.p.well);
        let mut q = card.inset(16.0, 0.0);
        ui.c.icon(if d.removable { g::USB } else { g::DRIVE }, q.cut_left(24.0), 20.0, ui.p.text);
        q.cut_left(14.0);
        let device = if d.device.is_empty() { &d.name } else { &d.device };
        ui.say(device, rect(q.x, card.y + 12.0, q.w, 20.0), 13.5, 600, ui.p.text);
        let holds = if d.total > 0 {
            trf!("{} of {} used", bytes(d.total.saturating_sub(d.free)), bytes(d.total))
        } else if d.blank {
            tr("Not formatted").to_string()
        } else {
            tr("Empty").to_string()
        };
        ui.say(&holds, rect(q.x, card.y + 32.0, q.w, 18.0), 12.5, 400, ui.p.dim);
        for (s, weight, color) in parts {
            a.cut_top(12.0);
            for l in wrap_lines(s, room(weight), 13.0, ui) {
                ui.say(l, a.cut_top(19.0), 13.0, weight, color);
            }
        }
        a.cut_top(20.0);
        let mut row = a.cut_top(34.0);
        // The second half of a double click must not go on from here.
        let ready = m.users.is_some() && ui.i.now - m.born > 0.4;
        if m.users.is_some() && !ready {
            ui.again(m.born + 0.41);
        }
        let mut done = ui.button("fm_no", row.cut_left(110.0), if stop.is_some() { tr("Close") } else { tr("Cancel") }, true, true);
        if stop.is_none() {
            let label = tr("Open the format window");
            let bw = ui.width(label, 13.0, 600) + 36.0;
            if ui.button("fm_go", row.cut_right(bw), label, false, ready) {
                let (path, volume) = (d.path.clone(), d.volume.clone());
                self.leave(&path, ui.i.now);
                self.asks.push(Ask::Format { path, volume });
                done = true;
            }
        } else if d.needed.is_none() {
            let label = tr("Open the page file settings");
            let bw = ui.width(label, 13.0, 600) + 36.0;
            if ui.button("fm_page", row.cut_right(bw), label, false, ready) {
                self.asks.push(Ask::PageFile);
                done = true;
            }
        }
        ui.c.unlayer();
        if done || (ui.i.press[0] && !r.contains(ui.i.mouse.0, ui.i.mouse.1)) {
            self.format_modal = None;
        }
    }
    fn draw_duplicates(&mut self, ui: &mut Ui, size: (f32, f32)) {
        let Some(mut modal) = self.dup_modal.clone() else { return };
        for k in &ui.i.keys {
            if *k == Key::Escape {
                self.dup_modal = None;
                return;
            }
        }
        let t = ui.since(modal.born, 0.2);
        ui.c.fill(rect(0.0, 0.0, size.0, size.1), 0.0, Color::BLACK.alpha(0.42 * t));
        let (w, h) = ((size.0 - 40.0).min(720.0), (size.1 - 40.0).min(560.0));
        let r = rect((size.0 - w) / 2.0, (size.1 - h) / 2.0 + (1.0 - t) * 12.0, w, h);
        ui.c.layer(t);
        ui.float(r, 20.0);
        let mut a = r.inset(22.0, 18.0);
        let head = a.cut_top(28.0);
        ui.say(tr("Duplicate files"), rect(head.x, head.y, head.w - 34.0, head.h), 16.0, 600, ui.p.text);
        let mut close = false;
        if ui.icon_button("dup_close", head.right_part(28.0), g::CLOSE, tr("Close"), true) {
            close = true;
        }
        a.cut_top(4.0);
        let selected_count = modal.checked.len();
        let selected_bytes: u64 = modal.groups.iter().map(|g| g.size.saturating_mul(g.paths.iter().filter(|p| modal.checked.contains(*p)).count() as u64)).sum();
        let sub = if modal.scanning {
            trf!("Scanning {}…", modal.dir)
        } else if modal.groups.is_empty() {
            trf!("{} — no exact duplicates found", modal.dir)
        } else {
            trf!("{} duplicate groups · {} selected to recycle ({})", modal.groups.len(), selected_count, bytes(selected_bytes))
        };
        let sub = if modal.online > 0 { format!("{sub} · {}", trf!("{} stored online left out", modal.online)) } else { sub };
        ui.say(&sub, a.cut_top(20.0), 12.0, 400, ui.p.dim);
        a.cut_top(10.0);
        let mut foot = a.cut_bottom(36.0);
        a.cut_bottom(10.0);
        let can_recycle = !modal.scanning && !modal.checked.is_empty() && self.wish.is_none();
        let do_recycle = ui.button("dup_recycle", foot.cut_right(216.0), tr("Move duplicates to Recycle Bin"), true, can_recycle);
        foot.cut_right(8.0);
        if ui.button("dup_cancel", foot.cut_right(84.0), tr("Close"), false, true) {
            close = true;
        }
        if !modal.scanning && !modal.groups.is_empty() {
            if ui.button("dup_auto", foot.cut_left(136.0), tr("Keep newest/first"), false, true) {
                modal.checked.clear();
                for g in &modal.groups {
                    for p in g.paths.iter().skip(1) {
                        modal.checked.insert(p.clone());
                    }
                }
            }
            foot.cut_left(6.0);
            if ui.button("dup_none", foot.cut_left(84.0), tr_ctx("Clear|empty", "Clear"), false, !modal.checked.is_empty()) {
                modal.checked.clear();
            }
        }
        ui.c.fill(a, 10.0, ui.p.well);
        ui.clip(a);
        if modal.scanning {
            ui.say_mid(tr("Scanning files (size → 4 KB head/tail → SHA-256)…"), a.inset(14.0, 0.0), 13.0, 400, ui.p.dim);
        } else if modal.groups.is_empty() {
            ui.say_mid(tr("No exact duplicate files found in this folder"), a.inset(14.0, 0.0), 13.0, 400, ui.p.dim);
        } else {
            const GH: f32 = 28.0;
            const RH: f32 = 28.0;
            const GAP: f32 = 6.0;
            let total: f32 = modal.groups.iter().map(|g| GH + g.paths.len() as f32 * RH + GAP).sum::<f32>() + 12.0;
            let mut y = a.y + 6.0 - modal.scroll.at;
            let mut item_seq = 0usize;
            for (g_idx, grp) in modal.groups.iter().enumerate() {
                let g_hdr = rect(a.x + 8.0, y, a.w - 26.0, GH);
                if g_hdr.bottom() >= a.y && g_hdr.y <= a.bottom() {
                    ui.c.fill(g_hdr, 6.0, ui.p.card);
                    let waste = grp.size.saturating_mul(grp.paths.len().saturating_sub(1) as u64);
                    let short_hash = &grp.hash[..grp.hash.len().min(8)];
                    let hdr_txt = trf!("Group {} · {} copies · {} each ({} reclaimable)", g_idx + 1, grp.paths.len(), bytes(grp.size), bytes(waste));
                    ui.say(&hdr_txt, rect(g_hdr.x + 10.0, g_hdr.y, (g_hdr.w - 92.0).max(40.0), g_hdr.h), 12.0, 600, ui.p.text);
                    ui.say_right(short_hash, rect(g_hdr.right() - 80.0, g_hdr.y, 72.0, g_hdr.h), 11.0, 400, ui.p.faint);
                }
                y += GH;
                for (p_idx, path) in grp.paths.iter().enumerate() {
                    let row = rect(a.x + 10.0, y, a.w - 28.0, RH);
                    if row.bottom() >= a.y && row.y <= a.bottom() {
                        let hid = nth(id("dup_row"), item_seq);
                        let h = ui.hit(hid, row);
                        ui.glow(hid, row, 7.0, h, false);
                        let is_checked = modal.checked.contains(path);
                        ui.part(hid, row, Part::Toggle(is_checked), || path.clone());
                        let mut q = row.inset(8.0, 0.0);
                        let cb = q.cut_left(18.0).center(16.0, 16.0);
                        ui.c.fill(cb, 4.0, if is_checked { ui.p.accent } else { ui.p.track });
                        ui.c.stroke(cb, 4.0, 1.0, if is_checked { ui.p.accent } else { ui.p.line });
                        if is_checked {
                            ui.c.icon(g::CHECK, cb, 10.5, ui.p.on_accent);
                        }
                        q.cut_left(8.0);
                        if !is_checked && p_idx == 0 {
                            let badge = q.cut_right(46.0).center(44.0, 18.0);
                            ui.c.fill(badge, 6.0, ui.p.good.alpha(0.18));
                            ui.say_mid(tr("Keep"), badge, 10.5, 600, ui.p.good);
                            q.cut_right(6.0);
                        }
                        let name = name_of(path);
                        let nw = (ui.width(name, 12.0, 500) + 12.0).min(q.w * 0.45);
                        ui.say(name, q.cut_left(nw), 12.0, 500, ui.p.text);
                        ui.say(&parent_of(path).unwrap_or_default(), q, 11.5, 400, ui.p.dim);
                        if h.click {
                            if is_checked {
                                modal.checked.remove(path);
                            } else {
                                modal.checked.insert(path.clone());
                            }
                        }
                    }
                    y += RH;
                    item_seq += 1;
                }
                y += GAP;
            }
            modal.scroll.run(ui, "dup_scroll", a, total);
        }
        ui.unclip();
        ui.c.unlayer();
        if do_recycle {
            let paths: Vec<String> = modal.groups.iter().flat_map(|g| g.paths.iter()).filter(|p| modal.checked.contains(*p)).cloned().collect();
            if !paths.is_empty() {
                self.cut_paste = false;
                self.emit_op(Op::Delete { paths, forever: false }, OpMode::Normal { cut_paste: false }, tr("Moving duplicates to Recycle Bin…"), ui.i.now);
            }
            self.dup_modal = None;
        } else if close || (ui.i.press[0] && !r.contains(ui.i.mouse.0, ui.i.mouse.1)) {
            self.dup_modal = None;
        } else {
            self.dup_modal = Some(modal);
        }
    }
}

fn norm_folder(p: &str) -> String {
    let p = raw::display_path(p);
    if p.len() == 2 && p.ends_with(':') {
        format!("{p}\\")
    } else if p.len() > 3 {
        p.trim_end_matches('\\').to_string()
    } else {
        p
    }
}

fn smart_label(q: &tags::SmartQuery, store: Option<&tags::TagStore>) -> String {
    match q {
        tags::SmartQuery::LargeFiles(min) => trf!("Large > {}", bytes(*min)),
        tags::SmartQuery::ModifiedWithinSecs(secs) if *secs <= 86_400 => tr("Modified today").into(),
        tags::SmartQuery::ModifiedWithinSecs(_) => tr("Recently modified").into(),
        tags::SmartQuery::Archives => tr("Archives").into(),
        tags::SmartQuery::Images => tr("Images").into(),
        tags::SmartQuery::Tagged(id) => store.and_then(|s| s.def(id)).map_or_else(|| id.clone(), |d| d.name.clone()),
    }
}

fn is_encrypted_error(err: &str) -> bool {
    let e = err.to_ascii_lowercase();
    e.contains("password") || e.contains("encrypt") || e.contains("passphrase")
}

fn is_highlighted_ext(ext: &str) -> bool {
    matches!(ext, "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "json" | "toml" | "yaml" | "yml" | "md" | "html" | "css" | "sql" | "ps1" | "sh" | "c" | "cpp" | "h" | "hpp" | "go")
}

fn token_style(kind: preview::TokenKind, p: &Palette) -> (Color, u16, f32) {
    match kind {
        preview::TokenKind::Plain => (p.text.alpha(0.92), 400, 12.5),
        preview::TokenKind::Keyword => (p.accent, 600, 12.5),
        preview::TokenKind::Type => (p.accent.mix(p.text, 0.35), 500, 12.5),
        preview::TokenKind::String => (p.good, 400, 12.5),
        preview::TokenKind::Comment => (p.faint, 400, 12.5),
        preview::TokenKind::Number => (p.warn, 500, 12.5),
        preview::TokenKind::Macro => (p.warn.mix(p.accent, 0.45), 500, 12.5),
        preview::TokenKind::Heading => (p.accent, 700, 13.5),
        preview::TokenKind::Accent => (p.accent.mix(p.good, 0.35), 500, 12.5),
    }
}

fn bucket_color(b: space::FileBucket) -> Color {
    match b {
        space::FileBucket::Video => Color::from_hsl(285.0, 0.65, 0.58),
        space::FileBucket::Archives => Color::from_hsl(32.0, 0.78, 0.55),
        space::FileBucket::Code => Color::from_hsl(195.0, 0.72, 0.52),
        space::FileBucket::Images => Color::from_hsl(150.0, 0.62, 0.48),
        space::FileBucket::Audio => Color::from_hsl(340.0, 0.70, 0.58),
        space::FileBucket::Apps => Color::from_hsl(230.0, 0.68, 0.60),
        space::FileBucket::Other => Color::from_hsl(215.0, 0.24, 0.52),
    }
}

fn is_sharing_violation(err: &str) -> bool {
    let e = err.to_ascii_lowercase();
    e.contains("sharing violation")
        || e.contains("lock violation")
        || e.contains("being used by another process")
        || e.contains("used by another process")
        || e.contains("0x80070020")
        || e.contains("0x80070021")
        || e.contains("cannot access the file")
}

fn wrap_lines<'a>(s: &'a str, max_w: f32, size: f32, ui: &Ui) -> Vec<&'a str> {
    let mut out = Vec::new();
    for para in s.split('\n') {
        let line = para.trim_end_matches('\r');
        if line.is_empty() || ui.width(line, size, 400) <= max_w {
            out.push(line);
            continue;
        }
        let mut start = 0;
        while start < line.len() {
            if ui.width(&line[start..], size, 400) <= max_w {
                out.push(&line[start..]);
                break;
            }
            let mut last_ok = start;
            let mut split = None;
            for (rel, ch) in line[start..].char_indices() {
                let idx = start + rel;
                let end = idx + ch.len_utf8();
                if ui.width(&line[start..end], size, 400) > max_w {
                    split = Some(if last_ok > start {
                        last_ok
                    } else if idx > start {
                        idx
                    } else {
                        end
                    });
                    break;
                }
                if ch == ' ' {
                    last_ok = end;
                }
            }
            let Some(split) = split else {
                out.push(&line[start..]);
                break;
            };
            out.push(line[start..split].trim_end());
            start = split;
            while start < line.len() && line[start..].starts_with(' ') {
                start += 1;
            }
        }
    }
    out
}

struct Layout {
    tabs: Rect,
    bar: Rect,
    side: Rect,
    card: Rect,
    tools: Rect,
    head: Rect,
    list: Rect,
    left_box: Rect,
    left_head: Rect,
    left_list: Rect,
    right_box: Rect,
    right_head: Rect,
    right_list: Rect,
    pane: Rect,
    status: Rect,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SectionKind {
    Smart,
    Tags,
}
#[derive(Clone, Debug)]
enum SideRow {
    Head(&'static str),
    Section(&'static str, SectionKind, bool),
    Item(String, char),
    Tag(usize),
    Drive(usize),
}
trait RightPart {
    fn right_part(self, w: f32) -> Rect;
}
impl RightPart for Rect {
    fn right_part(mut self, w: f32) -> Rect {
        self.cut_right(w).center(w, w)
    }
}

/// A folder of glass, in the colour of the accent.
pub fn folder(ui: &mut Ui, r: Rect, glyph: Option<char>, k: f32) {
    let (w, h) = (r.w, r.w * 0.80);
    let y = r.cy() - h / 2.0;
    let a = ui.p.accent;
    let (h0, s0, l0) = a.hsl();
    let tone = |l: f32, s: f32| Color::from_hsl(h0, (s0 * s).min(1.0), l);
    let q = (w * 0.13).clamp(1.5, 16.0);
    let (back, front, light) = (tone((l0 * 0.60).max(0.28), 0.80), tone((l0 * 0.92).max(0.45), 0.92), tone((l0 * 1.16).min(0.86), 0.95));
    ui.c.fill(rect(r.x, y, w * 0.46, h * 0.40), q, back.alpha(k));
    ui.c.fill(rect(r.x, y + h * 0.13, w, h * 0.80), q, back.alpha(k));
    let f = rect(r.x, y + h * 0.27, w, h * 0.73);
    ui.c.gradient(f, q, &[(0.0, light.alpha(k)), (1.0, front.alpha(k))], false);
    if w >= 30.0 {
        ui.c.gradient(rect(f.x, f.y, f.w, f.h * 0.5), q, &[(0.0, Color::WHITE.alpha(0.24 * k)), (1.0, Color::WHITE.alpha(0.0))], false);
        ui.c.stroke(f, q, 1.0, Color::WHITE.alpha(0.20 * k));
        if let Some(g) = glyph {
            ui.c.icon(g, rect(f.x, f.y, f.w, f.h), w * 0.34, tone(0.16, 0.7).alpha(0.78 * k));
        }
    }
}
/// A sheet of paper, until the real picture is there.
fn page(ui: &mut Ui, r: Rect, ext: &str, k: f32) {
    let h = r.h * 0.94;
    let p = r.center(h * 0.78, h);
    let q = (r.w * 0.10).clamp(1.5, 12.0);
    ui.c.gradient(p, q, &[(0.0, Color::WHITE.alpha(0.24 * k)), (1.0, Color::WHITE.alpha(0.12 * k))], false);
    ui.c.stroke(p, q, 1.0, Color::WHITE.alpha(0.18 * k));
    if r.w >= 40.0 {
        let s: String = ext.chars().take(4).collect::<String>().to_uppercase();
        ui.say_mid(&s, rect(p.x, p.bottom() - p.h * 0.36, p.w, p.h * 0.26), (r.w * 0.15).min(20.0), 700, ui.p.text.alpha(0.75 * k));
    }
}
/// Where a preview goes in a window of this size.
fn glance_box(size: (f32, f32)) -> Rect {
    let (w, h) = ((size.0 - 90.0).min(1180.0), size.1 - 90.0);
    rect((size.0 - w) / 2.0, (size.1 - h) / 2.0, w, h)
}
/// Its head, the part that shows something, and the one for checksums. Something that plays has its buttons below it.
fn glance_parts(r: Rect, e: &Entry, plays: bool) -> (Rect, Rect, Option<Rect>) {
    let mut a = r.inset(20.0, 14.0);
    let head = a.cut_top(34.0);
    a.cut_top(8.0);
    let sums = (!e.dir && !e.online && pack::parse_entry_path(&e.path).is_none() && a.h > 220.0).then(|| a.cut_bottom(76.0));
    a.cut_bottom(if plays { 48.0 } else { 6.0 });
    (head, a, sums)
}
/// How large the picture or the icon is in it.
fn glance_sign(a: Rect, e: &Entry) -> Rect {
    match ext_of(&e.name) {
        _ if e.online => a.center(120.0, 120.0).offset(0.0, -60.0),
        x if !e.dir && PICTURES.contains(&x.as_str()) => a,
        _ => a.center(180.0, 180.0),
    }
}
/// A long name on two lines.
fn halves(ui: &Ui, s: &str, w: f32, size: f32) -> (String, String) {
    if ui.width(s, size, 400) <= w {
        return (s.into(), String::new());
    }
    let c: Vec<char> = s.chars().collect();
    let mut n = c.len();
    let part = |n: usize| c[..n].iter().collect::<String>();
    while n > 1 && ui.width(&part(n), size, 400) > w {
        n -= 1 + n / 24;
    }
    // Better between two words, if there is a place near the end.
    if let Some(b) = (n.saturating_sub(12)..n).rev().find(|i| matches!(c.get(*i), Some(' ' | '_' | '-' | '.'))).filter(|b| *b > 3) {
        n = b + 1;
    }
    (part(n), c[n..].iter().collect::<String>().trim_start().to_string())
}

#[cfg(test)]
mod tests;
