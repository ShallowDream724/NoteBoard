//! The CPUI icon set: line icons on a 24 × 24 grid, stroked 2 units wide with round caps and
//! joins.
//!
//! Every icon is plain geometry made of [`Shape`]s, so any renderer can draw it. With the `std`
//! feature, on by default, [`IconName::to_svg`] writes an icon as SVG. The crate has no
//! dependencies and, without `std`, supports `no_std`.
//!
//! # Examples
//!
//! ```
//! use cpui_icons::{IconName, Shape};
//!
//! for shape in &IconName::Folder.shapes() {
//!     match shape {
//!         Shape::Line { from, to } => println!("line from {from:?} to {to:?}"),
//!         Shape::Circle { center, radius } => println!("circle at {center:?}, radius {radius}"),
//!         Shape::Arc { center, radius, start, end } => {
//!             println!("arc at {center:?}, radius {radius}, from {start}° to {end}°")
//!         }
//!     }
//! }
//! ```
#![no_std]

#[cfg(feature = "std")]
extern crate std;

mod place;
#[cfg(feature = "std")]
mod svg;

pub use place::Placement;

/// The side length of the grid the icons are drawn on.
pub const GRID: f32 = 24.0;

/// The stroke width, in grid units.
pub const STROKE_WIDTH: f32 = 2.0;

/// The most shapes an icon has.
const MAX_SHAPES: usize = 40;

/// One stroke of an icon, in grid units: x to the right, y downwards.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// A straight line.
    Line {
        /// The start point.
        from: (f32, f32),
        /// The end point.
        to: (f32, f32),
    },
    /// A full circle.
    Circle {
        /// The center.
        center: (f32, f32),
        /// The radius.
        radius: f32,
    },
    /// A circular arc from `start` to `end`, in degrees clockwise from the positive x axis.
    /// `end` is greater than `start`.
    Arc {
        /// The center.
        center: (f32, f32),
        /// The radius.
        radius: f32,
        /// The start angle, in degrees.
        start: f32,
        /// The end angle, in degrees.
        end: f32,
    },
}

/// A group of related icons.
///
/// # Examples
///
/// ```
/// use cpui_icons::{Category, IconName};
///
/// let arrows = IconName::ALL.iter().filter(|icon| icon.category() == Category::Arrows);
/// assert!(arrows.count() > 10);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Category {
    /// Arrows, chevrons and directions.
    Arrows,
    /// Common commands: add, close, copy, edit, search, settings.
    Actions,
    /// Status and feedback: success, information, warning, error.
    Status,
    /// Files and folders.
    Files,
    /// Text and formatting.
    Text,
    /// Layout, panels and windows.
    Layout,
    /// Images, audio and video.
    Media,
    /// Messages, mail and notifications.
    Communication,
    /// Devices, hardware and connectivity.
    Devices,
    /// Code, version control and development tools.
    Development,
    /// People, accounts and security.
    Account,
    /// Maps, places and navigation.
    Places,
    /// Shopping and payment.
    Commerce,
    /// Time and dates.
    Time,
    /// Weather and nature.
    Nature,
    /// Drawing and design tools.
    Design,
    /// Shapes and symbols.
    Symbols,
}

impl Category {
    /// All categories, in display order.
    pub const ALL: &'static [Category] = &[
        Category::Arrows,
        Category::Actions,
        Category::Status,
        Category::Files,
        Category::Text,
        Category::Layout,
        Category::Media,
        Category::Communication,
        Category::Devices,
        Category::Development,
        Category::Account,
        Category::Places,
        Category::Commerce,
        Category::Time,
        Category::Nature,
        Category::Design,
        Category::Symbols,
    ];

    /// The category's name in English, for display.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui_icons::Category;
    ///
    /// assert_eq!(Category::Files.name(), "Files and folders");
    /// ```
    pub const fn name(self) -> &'static str {
        match self {
            Category::Arrows => "Arrows",
            Category::Actions => "Actions",
            Category::Status => "Status",
            Category::Files => "Files and folders",
            Category::Text => "Text and formatting",
            Category::Layout => "Layout",
            Category::Media => "Media",
            Category::Communication => "Communication",
            Category::Devices => "Devices",
            Category::Development => "Development",
            Category::Account => "Account and security",
            Category::Places => "Places",
            Category::Commerce => "Commerce",
            Category::Time => "Time",
            Category::Nature => "Weather and nature",
            Category::Design => "Design",
            Category::Symbols => "Shapes and symbols",
        }
    }
}

/// Declares the icons, each with its documentation, search keywords and category.
macro_rules! icons {
    ($($name:ident { $doc:literal, [$($keyword:literal),* $(,)?], $category:ident })*) => {
        /// The name of an icon.
        ///
        /// # Examples
        ///
        /// ```
        /// use cpui_icons::IconName;
        ///
        /// let icon = IconName::Folder;
        /// assert_eq!(icon.name(), "Folder");
        /// assert!(icon.keywords().contains(&"directory"));
        /// ```
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[non_exhaustive]
        pub enum IconName {
            $(#[doc = $doc] $name,)*
        }

        impl IconName {
            /// All icons, in alphabetical order of their names.
            ///
            /// # Examples
            ///
            /// ```
            /// use cpui_icons::IconName;
            ///
            /// assert!(IconName::ALL.contains(&IconName::Search));
            /// ```
            pub const ALL: &'static [IconName] = &[$(IconName::$name,)*];

            /// The icon's name, as written in code.
            ///
            /// # Examples
            ///
            /// ```
            /// use cpui_icons::IconName;
            ///
            /// assert_eq!(IconName::ExternalLink.name(), "ExternalLink");
            /// ```
            pub const fn name(self) -> &'static str {
                match self {
                    $(IconName::$name => stringify!($name),)*
                }
            }

            /// The category the icon belongs to.
            ///
            /// # Examples
            ///
            /// ```
            /// use cpui_icons::{Category, IconName};
            ///
            /// assert_eq!(IconName::Folder.category(), Category::Files);
            /// ```
            pub const fn category(self) -> Category {
                match self {
                    $(IconName::$name => Category::$category,)*
                }
            }

            /// English words that describe the icon, for search.
            ///
            /// # Examples
            ///
            /// ```
            /// use cpui_icons::IconName;
            ///
            /// assert!(IconName::Trash.keywords().contains(&"delete"));
            /// ```
            pub const fn keywords(self) -> &'static [&'static str] {
                match self {
                    $(IconName::$name => &[$($keyword),*],)*
                }
            }
        }
    };
}

icons! {
    AlarmClock { "An alarm clock.", ["alarm", "clock", "reminder", "wake"], Time }
    Alert { "An exclamation mark in a circle: alert.", ["exclamation", "circle", "error", "attention"], Status }
    AlignCenter { "Lines centered: align center.", ["align", "center", "text", "paragraph"], Text }
    AlignJustify { "Lines of equal length: justify.", ["align", "justify", "text", "paragraph"], Text }
    AlignLeft { "Lines aligned to the left edge.", ["align", "left", "text", "paragraph"], Text }
    AlignRight { "Lines aligned to the right edge.", ["align", "right", "text", "paragraph"], Text }
    AngleBrackets { "Angle brackets without a slash: source code or markup.", ["angle", "brackets", "code", "markup"], Development }
    Archive { "A box with a lid: archive.", ["archive", "box", "store", "storage"], Actions }
    ArrowDown { "An arrow pointing down.", ["arrow", "down"], Arrows }
    ArrowDownLeft { "An arrow pointing down and left: pull.", ["arrow", "pull", "incoming", "diagonal"], Arrows }
    ArrowLeft { "An arrow pointing left.", ["arrow", "left", "back"], Arrows }
    ArrowLeftRight { "Two opposite arrows: swap left and right.", ["swap", "exchange", "horizontal", "transfer"], Arrows }
    ArrowRight { "An arrow pointing right.", ["arrow", "right", "forward"], Arrows }
    ArrowUp { "An arrow pointing up.", ["arrow", "up"], Arrows }
    ArrowUpRight { "An arrow pointing up and to the right: open, or push.", ["arrow", "diagonal", "external", "open", "push"], Arrows }
    Asterisk { "An asterisk.", ["asterisk", "star", "required", "wildcard"], Symbols }
    AtSign { "An at sign.", ["at", "mention", "email"], Symbols }
    Award { "A medal with two loose ribbons: an award, license or certificate.", ["award", "medal", "license", "certificate", "badge"], Symbols }
    Ban { "A circle with a slash: not allowed.", ["ban", "block", "forbidden", "disabled"], Status }
    Battery { "A battery: power.", ["battery", "power", "charge", "energy"], Devices }
    BatteryLow { "A nearly empty battery: low power.", ["battery", "low", "power", "charge"], Devices }
    Bell { "A bell: notifications.", ["notification", "alert"], Communication }
    BellOff { "A struck-through bell: notifications off.", ["notification", "mute", "silent", "off"], Communication }
    Bluetooth { "The Bluetooth rune: Bluetooth.", ["bluetooth", "wireless", "pairing"], Devices }
    Bold { "A bold letter B.", ["bold", "strong", "text", "format"], Text }
    Bookmark { "A ribbon with a notch: bookmark.", ["bookmark", "mark", "save"], Actions }
    Braces { "Curly braces: module.", ["braces", "module", "namespace", "object"], Development }
    Brackets { "Square brackets: section.", ["brackets", "section", "array", "config"], Development }
    Brush { "A paint brush.", ["brush", "paint", "art", "style"], Design }
    Bug { "A bug: a defect or debugging.", ["bug", "debug", "defect", "issue"], Development }
    Building { "An office building.", ["building", "office", "company", "organization"], Places }
    Calendar { "A calendar.", ["date"], Time }
    CalendarCheck { "A calendar with a check mark: a scheduled or done date.", ["calendar", "scheduled", "done", "event"], Time }
    Callout { "An i in a rounded square: a callout.", ["callout", "note", "info", "admonition"], Text }
    Camera { "A camera: photo.", ["camera", "photo", "picture", "capture"], Media }
    Card { "A card with a header: type.", ["card", "type", "class", "struct"], Layout }
    Check { "A check mark.", ["tick", "done"], Actions }
    ChevronDown { "A chevron pointing down.", ["chevron", "down", "expand"], Arrows }
    ChevronLeft { "A chevron pointing left.", ["chevron", "left", "previous"], Arrows }
    ChevronRight { "A chevron pointing right.", ["chevron", "right", "next"], Arrows }
    ChevronUp { "A chevron pointing up.", ["chevron", "up", "collapse"], Arrows }
    ChevronUpDown { "A chevron up above a chevron down: select.", ["chevron", "select", "dropdown", "popup"], Arrows }
    ChevronsLeft { "Two chevrons pointing left: take the other side.", ["chevrons", "left", "apply", "back"], Arrows }
    ChevronsRight { "Two chevrons pointing right: take this side.", ["chevrons", "right", "apply", "forward"], Arrows }
    Circle { "A circle.", ["circle", "shape", "round"], Symbols }
    ClearResults { "Lines of results with a cross: clear search results.", ["clear", "results", "search", "dismiss"], Actions }
    Clipboard { "A clipboard: paste.", ["clipboard", "paste", "board"], Actions }
    ClipboardCheck { "A clipboard with a check: copied or done.", ["clipboard", "copied", "done", "task"], Actions }
    Clock { "A clock.", ["time"], Time }
    Close { "A cross: close.", ["cross", "x", "dismiss"], Actions }
    Cloud { "A cloud: remote.", ["cloud", "remote", "online"], Development }
    CloudRain { "A cloud with rain.", ["rain", "weather", "cloud", "storm"], Nature }
    Code { "Angle brackets around a slash: code.", ["code", "source", "brackets", "editor"], Development }
    Coffee { "A tapered cup with two wisps of steam: coffee or a hot drink.", ["coffee", "cup", "tea", "steam", "break"], Symbols }
    CollapseAll { "Stacked cards: collapse all.", ["collapse", "fold", "stack", "cards"], Arrows }
    CollapseDown { "A chevron pointing down at a line: collapse downwards.", ["collapse", "panel", "down"], Arrows }
    CollapseLeft { "A chevron pointing left at a line: collapse to the left.", ["collapse", "panel", "left", "sidebar"], Arrows }
    CollapseRight { "A chevron pointing right at a line: collapse to the right.", ["collapse", "panel", "right", "sidebar"], Arrows }
    CollapseUp { "A chevron pointing up at a line: collapse upwards.", ["collapse", "panel", "up"], Arrows }
    Commit { "A node on a line: commit.", ["commit", "node", "git", "revision"], Development }
    Compare { "A box split into two columns: compare side by side.", ["compare", "diff", "side", "columns"], Layout }
    Compass { "A compass: explore.", ["explore", "direction", "navigation", "north"], Places }
    Containers { "Stacked containers on a hull: containers.", ["containers", "stack", "shipping", "deploy"], Development }
    Contrast { "A half-filled circle: appearance.", ["appearance", "theme", "contrast", "dark", "light"], Nature }
    Copy { "Copy.", ["duplicate", "clipboard"], Actions }
    Cpu { "A chip with pins: processor.", ["cpu", "processor", "chip", "hardware"], Devices }
    CreditCard { "A credit card: payment.", ["card", "payment", "pay", "bank"], Commerce }
    Crop { "Crop marks: crop an image.", ["crop", "trim", "cut", "image"], Design }
    Cube { "A cube: function.", ["cube", "function", "method", "box"], Development }
    Database { "A cylinder: database.", ["database", "cylinder", "storage", "data", "sql"], Devices }
    Details { "A chevron over indented lines: collapsible details.", ["details", "collapse", "disclosure", "toggle"], Text }
    Diagram { "Two boxes joined by a line: a diagram.", ["diagram", "flowchart", "chart", "graph"], Development }
    Divider { "A long line between two short ones: a divider.", ["divider", "separator", "rule", "horizontal"], Text }
    DollarSign { "A dollar sign: money or price.", ["dollar", "money", "price", "currency"], Commerce }
    Download { "Download.", ["save"], Actions }
    DownloadLine { "An arrow dropping onto a line: download.", ["download", "save", "fetch", "pull"], Actions }
    Droplet { "A water drop.", ["water", "drop", "liquid", "humidity"], Nature }
    Edit { "A pencil: edit.", ["pencil", "write"], Actions }
    Eraser { "An eraser: clear or erase.", ["eraser", "erase", "clear", "remove"], Design }
    Error { "A cross in a circle: error.", ["cross", "circle", "failure"], Status }
    Expand { "Arrows to opposite corners: expand.", ["fullscreen", "maximize", "enlarge"], Arrows }
    ExpandAll { "A card with a plus under a back layer: expand all.", ["expand", "all", "unfold", "open"], Arrows }
    ExternalLink { "Open externally.", ["open", "link"], Actions }
    Eye { "An eye: show.", ["show", "visible", "view"], Actions }
    EyeOff { "A struck-out eye: hide.", ["hide", "hidden"], Actions }
    FastForward { "Two triangles pointing right: fast forward.", ["forward", "fast", "seek"], Media }
    File { "A file.", ["document"], Files }
    FileArchive { "A file with a zipper: an archive.", ["file", "archive", "zip", "compressed"], Files }
    FileAudio { "A file with a music note: audio.", ["file", "audio", "music", "sound"], Files }
    FileBinary { "A file with two rows of dots: a binary or library.", ["file", "binary", "executable", "library"], Files }
    FileCode { "A file with angle brackets: source code.", ["file", "code", "source", "program"], Files }
    FileConfig { "A file with a gear: configuration.", ["file", "config", "settings", "gear"], Files }
    FileData { "A file with two key and value rows: data.", ["file", "data", "keys", "values"], Files }
    FileDocker { "A file with stacked containers on a hull: Docker.", ["file", "docker", "container", "compose"], Files }
    FileFont { "A file with a letter A: a font.", ["file", "font", "typeface", "type"], Files }
    FileGit { "A file with a branch graph: a Git file.", ["file", "git", "branch", "ignore"], Files }
    FileImage { "A file with mountains and a sun: an image.", ["file", "image", "picture", "photo"], Files }
    FileInfo { "A file with a letter i: a readme.", ["file", "readme", "info", "about"], Files }
    FileJson { "A file with curly braces: JSON.", ["file", "json", "braces", "data"], Files }
    FileKey { "A file with a key: environment variables or secrets.", ["file", "key", "env", "secret"], Files }
    FileLicense { "A file with a ribboned badge: a license.", ["file", "license", "badge", "legal"], Files }
    FileLock { "A file with a padlock: a lock file, certificate or key.", ["file", "lock", "certificate", "secure"], Files }
    FileMarkdown { "A file with a hash sign: Markdown.", ["file", "markdown", "hash", "heading"], Files }
    FileOpen { "A file with an arrow pointing out: open a file.", ["file", "open", "external"], Files }
    FilePackage { "A file with a cube: a package manifest.", ["file", "package", "manifest", "dependencies"], Files }
    FilePlus { "A file with a plus: new file.", ["file", "new", "add", "create"], Files }
    FileShell { "A file with a prompt: a shell script.", ["file", "shell", "script", "terminal"], Files }
    FileText { "A file with lines of text: a document or log.", ["file", "text", "document", "log"], Files }
    FileVideo { "A file with a play triangle: video.", ["file", "video", "movie", "media"], Files }
    Files { "Two stacked sheets: files.", ["documents", "pages", "explorer"], Files }
    Film { "A film strip: film.", ["film", "movie", "cinema", "reel"], Media }
    Filter { "A funnel: filter.", ["funnel"], Actions }
    Flag { "A flag: mark or report.", ["flag", "report", "mark", "milestone"], Places }
    Flame { "A flame: fire, hot or trending.", ["fire", "hot", "trending", "burn"], Nature }
    FloatingWindow { "A card floating in a window: dialog.", ["dialog", "modal", "popup", "window"], Layout }
    Folder { "A folder.", ["directory"], Files }
    FolderOpen { "An open folder with its front tipped forward.", ["folder", "open", "directory", "expanded"], Files }
    FolderPlus { "A folder with a plus sign: new folder.", ["folder", "new", "add", "directory"], Files }
    Folders { "A stack of folders: a box under two shorter layers.", ["folders", "stack", "project", "workspace"], Files }
    Font { "A letter A: a font.", ["font", "typeface", "letter", "type"], Text }
    Format { "Indented lines: format code.", ["format", "indent", "lines", "prettify"], Text }
    Gear { "A gear: settings.", ["settings", "cog", "preferences", "gear"], Actions }
    Gift { "A gift box: a present or reward.", ["gift", "present", "reward", "bonus"], Commerce }
    GitBranch { "Two commits joined by a curve: a Git branch.", ["git", "branch", "merge", "version"], Development }
    Globe { "A globe: web.", ["web", "internet", "browser", "world"], Places }
    GripHorizontal { "Two rows of dots: drag handle.", ["grip", "drag", "handle", "reorder"], Actions }
    GripVertical { "Two columns of dots: drag handle.", ["grip", "drag", "handle", "reorder"], Actions }
    HardDrive { "A drive box: disk storage.", ["drive", "disk", "storage", "hardware"], Devices }
    Hash { "A number sign.", ["hash", "number", "pound", "channel"], Symbols }
    Heading1 { "An H with a 1: first-level heading.", ["heading", "title", "h1"], Text }
    Heading2 { "An H with a 2: second-level heading.", ["heading", "subtitle", "h2"], Text }
    Heading3 { "An H with a 3: third-level heading.", ["heading", "section", "h3"], Text }
    Headphones { "A pair of headphones: listening.", ["headphones", "audio", "listen", "headset"], Media }
    Heart { "A heart: favorite.", ["favorite", "like"], Symbols }
    Help { "A question mark in a circle: help.", ["question"], Status }
    Highlight { "A letter A over a line: highlighted text.", ["highlight", "mark", "text", "color"], Text }
    History { "A clock with a backward arrow: history.", ["history", "log", "recent", "time"], Time }
    Home { "A house: home.", ["house"], Places }
    Hourglass { "An hourglass: waiting.", ["hourglass", "wait", "loading", "time"], Time }
    IgnoredFiles { "A file struck through: ignored files.", ["ignored", "file", "hidden", "exclude"], Files }
    Image { "Mountains and a sun in a frame: an image.", ["image", "picture", "photo", "landscape"], Media }
    Inbox { "A tray with a slot: inbox.", ["inbox", "tray", "messages", "received"], Communication }
    Indent { "Lines with an arrow pointing right: indent.", ["indent", "increase", "text", "tab"], Text }
    Infinity { "An infinity sign.", ["infinity", "infinite", "loop", "unlimited"], Symbols }
    Info { "An i in a circle: information.", ["information", "about"], Status }
    InfoLetter { "A letter i: information or a readme.", ["information", "readme", "letter"], Status }
    InlineMath { "A cross between two bars: inline math.", ["math", "inline", "formula", "variable"], Text }
    Italic { "A slanted letter I: italic.", ["italic", "emphasis", "text", "format"], Text }
    Key { "A key with one tooth: a password, secret or access.", ["key", "password", "access", "secret", "env"], Account }
    KeyValue { "Two rows of a dot and a line: keys and values.", ["keys", "values", "data", "properties"], Development }
    Keyboard { "A keyboard: shortcuts.", ["keyboard", "shortcuts", "keys", "keybindings"], Devices }
    Laptop { "An open laptop: computer.", ["laptop", "computer", "notebook", "device"], Devices }
    Layers { "Stacked layers.", ["layers", "stack", "levels", "arrange"], Design }
    Leaf { "A leaf: nature or eco.", ["leaf", "nature", "eco", "plant"], Nature }
    Lightbulb { "A light bulb: an idea or tip.", ["idea", "tip", "hint", "light"], Symbols }
    Link { "Two chain links: a link.", ["link", "url", "chain", "hyperlink"], Actions }
    List { "A list.", ["items"], Text }
    ListOrdered { "Lines numbered 1 and 2: an ordered list.", ["list", "ordered", "numbered"], Text }
    ListTree { "An indented list: tree view.", ["tree", "hierarchy", "outline", "indent"], Layout }
    Loader { "A ring with a gap: loading.", ["loading", "spinner", "progress", "busy"], Status }
    Locate { "A circle with four ticks: locate.", ["target", "crosshair", "focus", "find"], Actions }
    Lock { "A closed lock.", ["locked", "secure"], Account }
    LockKeyhole { "A closed lock with a keyhole.", ["locked", "secure", "keyhole", "private"], Account }
    LogIn { "An arrow entering a door: sign in.", ["login", "signin", "enter"], Actions }
    LogOut { "An arrow leaving a door: sign out.", ["logout", "signout", "exit", "leave"], Actions }
    Mail { "An envelope: mail.", ["envelope", "email"], Communication }
    Map { "A folded map.", ["map", "route", "directions", "atlas"], Places }
    MapPin { "A map pin: a location.", ["location", "place", "marker", "address"], Places }
    Markdown { "An M and a down arrow in a box: Markdown.", ["markdown", "document", "text"], Text }
    Menu { "Three horizontal lines: menu.", ["hamburger", "lines"], Layout }
    MessageCircle { "A round speech bubble: message.", ["message", "chat", "comment", "bubble"], Communication }
    MessageSquare { "A square speech bubble: message.", ["message", "chat", "comment", "feedback"], Communication }
    Mic { "A microphone: voice input.", ["microphone", "voice", "record", "audio"], Media }
    MicOff { "A struck-through microphone: muted input.", ["microphone", "mute", "voice", "off"], Media }
    Minus { "A minus sign.", ["subtract", "remove"], Actions }
    MinusCircle { "A minus in a circle: remove.", ["remove", "subtract", "delete", "minus"], Actions }
    Modules { "Four squares in a grid: modules.", ["modules", "grid", "blocks", "extensions"], Layout }
    Monitor { "A screen on a stand: desktop display.", ["monitor", "display", "screen", "desktop"], Devices }
    Moon { "A moon: dark.", ["dark", "night"], Nature }
    More { "Three dots: more.", ["dots", "ellipsis"], Actions }
    Mouse { "A computer mouse: pointer device.", ["mouse", "pointer", "click", "device"], Devices }
    Move { "Arrows in four directions: move.", ["move", "drag", "pan", "position"], Arrows }
    Music { "Two beamed notes: music.", ["music", "note", "song", "audio"], Media }
    MusicNote { "A single eighth note: audio.", ["music", "note", "audio", "sound"], Media }
    Navigation { "A navigation arrow: current direction.", ["navigation", "direction", "gps", "cursor"], Places }
    Outdent { "Lines with an arrow pointing left: outdent.", ["outdent", "decrease", "text", "dedent"], Text }
    Package { "A taped box with an open lid: package.", ["package", "box", "dependency", "shipping"], Development }
    Palette { "A painter's palette: colors or theme.", ["colors", "theme", "paint", "art"], Design }
    PanelBottom { "A window with a bottom panel.", ["panel", "bottom", "layout", "dock"], Layout }
    PanelBottomToEditor { "A bottom panel with an arrow up: move to the editor.", ["panel", "move", "editor", "up"], Layout }
    PanelRight { "A window with a right panel.", ["panel", "right", "layout", "dock"], Layout }
    PanelRightToEditor { "A right panel with an arrow left: move to the editor.", ["panel", "move", "editor", "left"], Layout }
    Paperclip { "A paper clip: attachment.", ["attachment", "attach", "clip", "file"], Communication }
    Pause { "Pause.", ["media"], Media }
    PenTool { "A pen nib: the vector pen tool.", ["pen", "vector", "draw", "bezier"], Design }
    Percent { "A percent sign.", ["percent", "percentage", "ratio", "discount"], Symbols }
    Phone { "A handset: call.", ["phone", "call", "telephone", "contact"], Communication }
    Pin { "A pushpin: pin.", ["pin", "attach", "keep"], Actions }
    Pipette { "An eyedropper: pick a color.", ["eyedropper", "color", "picker", "sample"], Design }
    Play { "Play.", ["media", "start"], Media }
    PlaySquare { "A play triangle in a rounded square: video.", ["play", "video", "movie", "media"], Media }
    Plus { "A plus sign.", ["add", "new"], Actions }
    PlusCircle { "A plus in a circle: add.", ["add", "new", "create", "plus"], Actions }
    Power { "A power symbol: turn on or off.", ["power", "shutdown", "on", "off"], Actions }
    Printer { "A printer: print.", ["print", "printer", "paper"], Actions }
    Prompt { "A prompt without a box: a shell script.", ["prompt", "shell", "script", "command"], Development }
    Quote { "Lines beside a bar: a block quote.", ["quote", "blockquote", "citation"], Text }
    Receipt { "A receipt: a bill or invoice.", ["receipt", "bill", "invoice", "order"], Commerce }
    Redo { "Redo.", ["repeat"], Arrows }
    Refresh { "Refresh.", ["reload", "sync"], Arrows }
    Regex { "A dot and an asterisk: a regular expression.", ["regex", "regular", "expression", "pattern"], Development }
    Repeat { "Two arrows in a loop: repeat.", ["repeat", "loop", "cycle", "again"], Arrows }
    Replace { "An arrow bending down into a text box: replace.", ["replace", "substitute", "swap", "text"], Actions }
    ReplaceAll { "An arrow bending down into stacked text boxes: replace all.", ["replace", "all", "substitute", "bulk"], Actions }
    ReturnKey { "A return arrow: enter.", ["enter", "return", "key", "newline"], Arrows }
    Rewind { "Two triangles pointing left: rewind.", ["rewind", "back", "seek"], Media }
    Rocket { "A rocket: launch or deploy.", ["rocket", "launch", "deploy", "release"], Development }
    Rollback { "An arrow turning back to the left: roll back.", ["rollback", "revert", "reset", "back"], Arrows }
    RotateCcw { "A circular arrow turning counterclockwise: rotate left.", ["rotate", "counterclockwise", "turn", "reset"], Arrows }
    Rss { "A dot with two waves: feed.", ["rss", "feed", "subscribe", "news"], Communication }
    Save { "A floppy disk: save.", ["save", "disk", "store", "floppy"], Actions }
    Scissors { "Scissors: cut.", ["cut", "scissors", "trim"], Actions }
    Search { "A magnifier: search.", ["magnifier", "find"], Actions }
    Send { "A paper plane: send.", ["send", "submit", "message", "plane"], Actions }
    Server { "Two stacked units: server.", ["server", "host", "remote", "machine"], Devices }
    Settings { "Two sliders with knobs: settings.", ["sliders", "preferences", "options", "adjust"], Actions }
    Share { "Three connected nodes: share.", ["share", "network", "connect", "send"], Actions }
    Shield { "A shield: security.", ["security", "protection", "safe", "guard"], Account }
    ShieldCheck { "A shield with a check mark: protected.", ["security", "verified", "protected", "safe"], Account }
    ShoppingBag { "A shopping bag.", ["bag", "shop", "buy", "store"], Commerce }
    ShoppingCart { "A shopping cart.", ["cart", "shop", "buy", "checkout"], Commerce }
    Shrink { "Arrows from opposite corners: shrink.", ["fullscreen", "exit", "minimize", "reduce"], Arrows }
    Shuffle { "Two crossing arrows: shuffle.", ["shuffle", "random", "mix"], Arrows }
    Sidebar { "A window with a left sidebar.", ["sidebar", "panel", "layout", "left"], Layout }
    SidebarCollapsed { "A window with a collapsed left sidebar.", ["sidebar", "collapsed", "hidden", "layout"], Layout }
    Sigma { "A sigma: a math formula.", ["math", "formula", "sum", "equation"], Text }
    SingleColumn { "A window split into top and bottom.", ["rows", "unified", "diff", "layout"], Layout }
    SkipBack { "A triangle against a bar: previous track.", ["previous", "skip", "back", "track"], Media }
    SkipForward { "A triangle against a bar: next track.", ["next", "skip", "forward", "track"], Media }
    Smartphone { "A phone screen: mobile.", ["smartphone", "mobile", "phone", "device"], Devices }
    Smile { "A smiling face: happy or feedback.", ["smile", "happy", "emoji", "feedback"], Symbols }
    Snowflake { "A snowflake: cold or frozen.", ["snow", "cold", "winter", "freeze"], Nature }
    Sort { "Up and down arrows: sort.", ["order"], Arrows }
    Sparkle { "Two four-pointed stars: generate.", ["sparkle", "magic", "ai", "generate"], Nature }
    SplitView { "A window split into two halves.", ["split", "columns", "preview", "layout"], Layout }
    SquareCheck { "A check mark in a rounded square: a task.", ["task", "todo", "checkbox", "done"], Text }
    Star { "A star.", ["favorite", "rating"], Symbols }
    Stop { "A square: stop.", ["stop", "media", "halt", "square"], Media }
    Strikethrough { "A letter S struck through.", ["strikethrough", "strike", "delete", "text"], Text }
    Success { "A check mark in a circle: success.", ["check", "circle", "done"], Status }
    Sun { "A sun: light.", ["light", "day"], Nature }
    SymbolField { "A circle with a dot: variable.", ["field", "variable", "constant", "property"], Development }
    Symlink { "A short arrow pointing up and right: a symbolic link.", ["symlink", "link", "shortcut", "alias"], Files }
    Sync { "Two arrows chasing around a circle: sync.", ["sync", "exchange", "remote"], Arrows }
    Table { "A box with a header row, two rows and a column: a table or spreadsheet.", ["table", "grid", "cells", "spreadsheet", "csv"], Text }
    TableOfContents { "Lines with alternate ones indented: a table of contents.", ["contents", "toc", "outline", "index"], Text }
    Tablet { "A tablet screen: tablet.", ["tablet", "ipad", "device", "screen"], Devices }
    Tag { "A tag: label.", ["tag", "label", "release"], Development }
    Terminal { "A prompt in a box: terminal.", ["terminal", "console", "shell", "prompt"], Devices }
    Text { "Three lines, the last short: text.", ["text", "paragraph", "heading", "lines"], Text }
    ThumbsDown { "A thumb pointing down: dislike or reject.", ["dislike", "reject", "bad", "no"], Symbols }
    ThumbsUp { "A thumb pointing up: like or approve.", ["like", "approve", "good", "yes"], Symbols }
    Timer { "A stopwatch: a timer.", ["timer", "stopwatch", "countdown", "duration"], Time }
    Trash { "A trash can: delete.", ["delete", "remove", "bin"], Actions }
    Triangle { "A triangle.", ["triangle", "shape"], Symbols }
    Truck { "A delivery truck: shipping.", ["truck", "delivery", "shipping", "transport"], Commerce }
    Type { "A letter T: text type.", ["type", "font", "text", "typography"], Text }
    Umbrella { "An umbrella: rain protection.", ["umbrella", "rain", "protection", "insurance"], Nature }
    Underline { "An underlined U: underline.", ["underline", "text", "format"], Text }
    Undo { "Undo.", ["revert"], Arrows }
    Unlink { "A broken chain link: unlink.", ["unlink", "broken", "disconnect", "detach"], Actions }
    Unlock { "An open lock.", ["unlocked", "open"], Account }
    Upload { "Upload.", ["send"], Actions }
    UploadLine { "An arrow rising from a line: upload.", ["upload", "send", "publish", "push"], Actions }
    Usb { "A USB plug: connector.", ["usb", "plug", "connector", "port"], Devices }
    User { "A person: user.", ["person", "account", "profile"], Account }
    UserCheck { "A person with a check mark: a verified user.", ["user", "verified", "approved", "friend"], Account }
    UserMinus { "A person with a minus: remove a user.", ["user", "remove", "delete"], Account }
    UserPlus { "A person with a plus: add a user.", ["user", "add", "invite", "new"], Account }
    Users { "Two people: a group.", ["people", "group", "team", "members"], Account }
    Video { "A video camera: video.", ["video", "camera", "record", "movie"], Media }
    Volume { "A speaker with one wave: volume.", ["volume", "speaker", "sound", "audio"], Media }
    VolumeHigh { "A speaker with two waves: loud volume.", ["volume", "speaker", "loud", "sound"], Media }
    VolumeOff { "A speaker with a cross: muted sound.", ["volume", "mute", "speaker", "silent"], Media }
    Wallet { "A wallet: balance or funds.", ["wallet", "money", "balance", "funds"], Commerce }
    Warning { "An exclamation mark in a triangle: warning.", ["caution", "exclamation"], Status }
    WholeWord { "Letters on a bracket: match whole words.", ["word", "whole", "match", "search"], Text }
    Wifi { "A dot with three waves: wireless network.", ["wifi", "wireless", "network", "signal"], Devices }
    WifiOff { "Struck-through waves: no network.", ["wifi", "offline", "disconnected", "network"], Devices }
    WindowMaximize { "A square: maximize the window.", ["window", "maximize", "square", "fullscreen"], Layout }
    WindowRestore { "Two overlapping squares: restore the window.", ["window", "restore", "unmaximize"], Layout }
    Worktree { "Two boxes joined by a bent line: a worktree checked out from the same repository.", ["worktree", "git", "checkout", "branch"], Development }
    Wrench { "A wrench: tools or maintenance.", ["wrench", "tool", "fix", "maintenance"], Development }
    Zap { "A lightning bolt: power or speed.", ["lightning", "power", "fast", "energy"], Nature }
    Zipper { "A box with a zipper: a compressed archive.", ["zipper", "archive", "zip", "compressed"], Files }
    ZoomIn { "A magnifier with a plus: zoom in.", ["zoom", "magnify", "enlarge", "bigger"], Actions }
    ZoomOut { "A magnifier with a minus: zoom out.", ["zoom", "magnify", "reduce", "smaller"], Actions }
}

impl IconName {
    /// The icon's strokes.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui_icons::{IconName, Shape};
    ///
    /// let close = IconName::Close.shapes();
    /// assert_eq!(close.len(), 2);
    /// assert!(matches!(close[0], Shape::Line { .. }));
    /// ```
    pub fn shapes(self) -> Shapes {
        let at = self as usize;
        Shapes(&TABLE.0[usize::from(TABLE.1[at])..usize::from(TABLE.1[at + 1])])
    }
}

/// How many shapes the icons have between them.
const TOTAL: usize = {
    let (mut total, mut at) = (0, 0);
    while at < IconName::ALL.len() {
        let mut shapes = Drawing::EMPTY;
        draw(IconName::ALL[at], &mut shapes);
        total += shapes.len;
        at += 1;
    }
    // The table counts in `u16`.
    assert!(total <= u16::MAX as usize);
    total
};

/// The shapes of every icon one after another, in the order of [`IconName::ALL`], and where
/// those of each begin. Worked out as the crate is built, which takes less room in a program
/// than code that draws each icon.
static TABLE: ([Shape; TOTAL], [u16; IconName::ALL.len() + 1]) = {
    let mut all = [Drawing::EMPTY.items[0]; TOTAL];
    let mut starts = [0; IconName::ALL.len() + 1];
    let (mut total, mut at) = (0, 0);
    while at < IconName::ALL.len() {
        // The place of an icon in the table is its number.
        assert!(IconName::ALL[at] as usize == at);
        let mut shapes = Drawing::EMPTY;
        draw(IconName::ALL[at], &mut shapes);
        let mut shape = 0;
        while shape < shapes.len {
            all[total + shape] = shapes.items[shape];
            shape += 1;
        }
        total += shapes.len;
        at += 1;
        starts[at] = total as u16;
    }
    (all, starts)
};

/// The strokes of an icon, returned by [`IconName::shapes`]. It dereferences to a slice.
#[derive(Debug, Clone, Copy)]
pub struct Shapes(&'static [Shape]);

impl core::ops::Deref for Shapes {
    type Target = [Shape];

    fn deref(&self) -> &[Shape] {
        self.0
    }
}

impl<'a> IntoIterator for &'a Shapes {
    type Item = &'a Shape;
    type IntoIter = core::slice::Iter<'a, Shape>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// The shapes of one icon while they are drawn into the table.
struct Drawing {
    items: [Shape; MAX_SHAPES],
    len: usize,
}

impl Drawing {
    const EMPTY: Drawing = Drawing {
        items: [Shape::Line {
            from: (0.0, 0.0),
            to: (0.0, 0.0),
        }; MAX_SHAPES],
        len: 0,
    };

    const fn push(&mut self, shape: Shape) {
        assert!(self.len < MAX_SHAPES, "too many shapes in an icon");
        self.items[self.len] = shape;
        self.len += 1;
    }

    const fn line(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.push(Shape::Line { from, to });
    }

    const fn path(&mut self, points: &[(f32, f32)]) {
        let mut at = 1;
        while at < points.len() {
            self.line(points[at - 1], points[at]);
            at += 1;
        }
    }

    /// A closed outline through `points`.
    const fn polygon(&mut self, points: &[(f32, f32)]) {
        self.path(points);
        if let (Some(&first), Some(&last)) = (points.first(), points.last()) {
            self.line(last, first);
        }
    }

    const fn circle(&mut self, center: (f32, f32), radius: f32) {
        self.push(Shape::Circle { center, radius });
    }

    const fn dot(&mut self, center: (f32, f32)) {
        self.circle(center, 0.25);
    }

    /// Angles in degrees, clockwise, with 0 pointing right.
    const fn arc(&mut self, center: (f32, f32), radius: f32, start: f32, end: f32) {
        self.push(Shape::Arc {
            center,
            radius,
            start,
            end,
        });
    }

    const fn rounded(&mut self, (x, y): (f32, f32), (w, h): (f32, f32), r: f32) {
        let (right, bottom) = (x + w, y + h);
        self.line((x + r, y), (right - r, y));
        self.line((right, y + r), (right, bottom - r));
        self.line((right - r, bottom), (x + r, bottom));
        self.line((x, bottom - r), (x, y + r));
        self.arc((x + r, y + r), r, 180.0, 270.0);
        self.arc((right - r, y + r), r, 270.0, 360.0);
        self.arc((right - r, bottom - r), r, 0.0, 90.0);
        self.arc((x + r, bottom - r), r, 90.0, 180.0);
    }

    /// A page with its top right corner folded over in a curve, under the file icons.
    const fn page(&mut self) {
        self.arc((9.375, 7.5), 4.5, 180.0, 270.0);
        self.path(&[(9.375, 3.0), (14.85, 3.0), (19.125, 7.275), (19.125, 16.5)]);
        self.arc((14.625, 16.5), 4.5, 0.0, 90.0);
        self.line((14.625, 21.0), (9.375, 21.0));
        self.arc((9.375, 16.5), 4.5, 90.0, 180.0);
        self.line((4.875, 16.5), (4.875, 7.5));
        // The fold is smaller than its rounding, so the curve bulges past the corner.
        self.arc((19.35, 2.775), 4.5, 90.0, 180.0);
    }

    /// An open tray with rounded bottom corners, under the download and upload icons.
    const fn tray(&mut self) {
        self.line((4.0, 15.0), (4.0, 18.0));
        self.arc((6.0, 18.0), 2.0, 90.0, 180.0);
        self.line((6.0, 20.0), (18.0, 20.0));
        self.arc((18.0, 18.0), 2.0, 0.0, 90.0);
        self.line((20.0, 18.0), (20.0, 15.0));
    }
}

const fn draw(name: IconName, s: &mut Drawing) {
    use IconName as I;
    match name {
        I::ArrowUp => {
            s.line((12.0, 19.0), (12.0, 5.0));
            s.path(&[(6.0, 11.0), (12.0, 5.0), (18.0, 11.0)]);
        }
        I::ArrowDown => {
            s.line((12.0, 5.0), (12.0, 19.0));
            s.path(&[(6.0, 13.0), (12.0, 19.0), (18.0, 13.0)]);
        }
        I::ArrowLeft => {
            s.line((19.0, 12.0), (5.0, 12.0));
            s.path(&[(11.0, 6.0), (5.0, 12.0), (11.0, 18.0)]);
        }
        I::ArrowRight => {
            s.line((5.0, 12.0), (19.0, 12.0));
            s.path(&[(13.0, 6.0), (19.0, 12.0), (13.0, 18.0)]);
        }
        I::Bell => {
            s.arc((12.0, 10.0), 6.0, 180.0, 360.0);
            s.line((6.0, 10.0), (6.0, 15.0));
            s.line((18.0, 10.0), (18.0, 15.0));
            s.path(&[(6.0, 15.0), (4.0, 17.5), (20.0, 17.5), (18.0, 15.0)]);
            s.arc((12.0, 18.5), 2.0, 30.0, 150.0);
        }
        I::Calendar => {
            s.line((6.0, 5.25), (18.0, 5.25));
            s.arc((18.0, 8.25), 3.0, 270.0, 360.0);
            s.line((21.0, 8.25), (21.0, 18.0));
            s.arc((18.0, 18.0), 3.0, 0.0, 90.0);
            s.line((18.0, 21.0), (6.0, 21.0));
            s.arc((6.0, 18.0), 3.0, 90.0, 180.0);
            s.line((3.0, 18.0), (3.0, 8.25));
            s.arc((6.0, 8.25), 3.0, 180.0, 270.0);
            s.line((3.0, 10.5), (21.0, 10.5));
            s.line((7.5, 3.0), (7.5, 7.5));
            s.line((16.5, 3.0), (16.5, 7.5));
        }
        I::Check => {
            s.path(&[(5.0, 12.0), (9.9, 16.55), (19.0, 7.1)]);
        }
        I::ChevronUp => s.path(&[(6.0, 15.0), (12.0, 9.0), (18.0, 15.0)]),
        I::ChevronDown => s.path(&[(6.0, 9.0), (12.0, 15.0), (18.0, 9.0)]),
        I::ChevronLeft => s.path(&[(15.0, 6.0), (9.0, 12.0), (15.0, 18.0)]),
        I::ChevronRight => s.path(&[(9.0, 6.0), (15.0, 12.0), (9.0, 18.0)]),
        I::Clock => {
            s.circle((12.0, 12.0), 9.0);
            s.path(&[(12.0, 7.0), (12.0, 12.0), (15.5, 14.0)]);
        }
        I::Close => {
            s.line((6.0, 6.0), (18.0, 18.0));
            s.line((18.0, 6.0), (6.0, 18.0));
        }
        I::Copy => {
            s.line((10.826, 8.478), (18.652, 8.478));
            s.arc((18.652, 10.826), 2.348, 270.0, 360.0);
            s.line((21.0, 10.826), (21.0, 18.652));
            s.arc((18.652, 18.652), 2.348, 0.0, 90.0);
            s.line((18.652, 21.0), (10.826, 21.0));
            s.arc((10.826, 18.652), 2.348, 90.0, 180.0);
            s.line((8.478, 18.652), (8.478, 10.826));
            s.arc((10.826, 10.826), 2.348, 180.0, 270.0);
            s.line((3.0, 15.522), (3.0, 5.348));
            s.arc((5.348, 5.348), 2.348, 180.0, 270.0);
            s.line((5.348, 3.0), (15.522, 3.0));
        }
        I::Download => {
            s.line((12.0, 4.0), (12.0, 15.0));
            s.path(&[(7.0, 10.0), (12.0, 15.0), (17.0, 10.0)]);
            s.tray();
        }
        I::Edit => {
            s.path(&[(4.0, 20.0), (5.0, 15.5), (16.0, 4.5)]);
            s.path(&[(4.0, 20.0), (8.5, 19.0), (19.5, 8.0)]);
            s.arc((17.75, 6.25), 2.47, 225.0, 405.0);
            s.line((13.5, 7.0), (17.0, 10.5));
        }
        I::Error => {
            s.circle((12.0, 12.0), 9.0);
            s.line((9.0, 9.0), (15.0, 15.0));
            s.line((15.0, 9.0), (9.0, 15.0));
        }
        I::ExternalLink => {
            s.line((12.0, 5.0), (6.0, 5.0));
            s.arc((6.0, 7.0), 2.0, 180.0, 270.0);
            s.line((4.0, 7.0), (4.0, 17.0));
            s.arc((6.0, 17.0), 2.0, 90.0, 180.0);
            s.line((6.0, 19.0), (16.0, 19.0));
            s.arc((16.0, 17.0), 2.0, 0.0, 90.0);
            s.line((18.0, 17.0), (18.0, 12.0));
            s.line((10.0, 13.0), (20.0, 3.0));
            s.path(&[(14.0, 3.0), (20.0, 3.0), (20.0, 9.0)]);
        }
        I::Eye => {
            s.arc((12.0, 16.8), 10.2, 208.072, 331.928);
            s.arc((12.0, 7.2), 10.2, 28.072, 151.928);
            s.circle((12.0, 12.0), 2.4);
        }
        I::EyeOff => {
            s.arc((12.0, 15.69), 10.19, 201.23, 338.77);
            s.arc((12.0, 8.31), 10.19, 21.23, 158.77);
            s.circle((12.0, 12.0), 3.0);
            s.line((4.0, 4.0), (20.0, 20.0));
        }
        I::File => s.page(),
        I::Filter => {
            s.line((3.0, 4.5), (21.0, 4.5));
            s.line((3.0, 4.5), (9.75, 12.75));
            s.line((21.0, 4.5), (14.25, 12.75));
            s.line((9.75, 12.75), (9.75, 20.25));
            s.path(&[(14.25, 12.75), (14.25, 18.0), (9.75, 20.25)]);
        }
        I::Folder => {
            s.line((3.75, 16.05), (3.75, 7.95));
            s.arc((6.15, 7.95), 2.4, 180.0, 270.0);
            s.path(&[(6.15, 5.55), (9.75, 5.55), (11.55, 7.95), (17.85, 7.95)]);
            s.arc((17.85, 10.35), 2.4, 270.0, 360.0);
            s.line((20.25, 10.35), (20.25, 16.05));
            s.arc((17.85, 16.05), 2.4, 0.0, 90.0);
            s.line((17.85, 18.45), (6.15, 18.45));
            s.arc((6.15, 16.05), 2.4, 90.0, 180.0);
        }
        I::Heart => {
            s.arc((7.8, 9.0), 4.2, 140.0, 360.0);
            s.arc((16.2, 9.0), 4.2, 180.0, 400.0);
            s.line((4.58, 11.7), (12.0, 19.5));
            s.line((19.42, 11.7), (12.0, 19.5));
        }
        I::Help => {
            s.circle((12.0, 12.0), 9.0);
            s.arc((12.0, 9.5), 2.8, 180.0, 405.0);
            s.line((13.98, 11.48), (12.0, 13.2));
            s.line((12.0, 13.2), (12.0, 13.8));
            s.dot((12.0, 17.0));
        }
        I::Home => {
            s.path(&[(3.0, 11.0), (12.0, 3.5), (21.0, 11.0)]);
            s.line((5.0, 10.0), (5.0, 19.0));
            s.arc((7.0, 19.0), 2.0, 90.0, 180.0);
            s.line((7.0, 21.0), (17.0, 21.0));
            s.arc((17.0, 19.0), 2.0, 0.0, 90.0);
            s.line((19.0, 19.0), (19.0, 10.0));
            s.path(&[(10.0, 21.0), (10.0, 15.0), (14.0, 15.0), (14.0, 21.0)]);
        }
        I::Info => {
            s.circle((12.0, 12.0), 9.0);
            s.line((12.0, 11.182), (12.0, 16.5));
            s.circle((12.0, 8.318), 0.205);
        }
        I::List => {
            // drawn 2 wide
            s.circle((4.955, 6.364), 0.528);
            s.circle((4.955, 12.0), 0.528);
            s.circle((4.955, 17.636), 0.528);
            s.line((9.182, 6.364), (20.455, 6.364));
            s.line((9.182, 12.0), (20.455, 12.0));
            s.line((9.182, 17.636), (20.455, 17.636));
        }
        I::Lock => {
            s.arc((12.0, 8.667), 4.667, 180.0, 360.0);
            s.line((7.333, 8.667), (7.333, 12.0));
            s.line((16.667, 8.667), (16.667, 12.0));
            s.line((5.72, 12.0), (18.28, 12.0));
            s.arc((18.28, 13.72), 1.72, 270.0, 360.0);
            s.line((20.0, 13.72), (20.0, 20.28));
            s.arc((18.28, 20.28), 1.72, 0.0, 90.0);
            s.line((18.28, 22.0), (5.72, 22.0));
            s.arc((5.72, 20.28), 1.72, 90.0, 180.0);
            s.line((4.0, 20.28), (4.0, 13.72));
            s.arc((5.72, 13.72), 1.72, 180.0, 270.0);
        }
        I::Mail => {
            s.rounded((3.0, 5.0), (18.0, 14.0), 2.0);
            s.path(&[(3.5, 7.0), (12.0, 13.0), (20.5, 7.0)]);
        }
        I::Menu => {
            s.line((4.0, 6.0), (20.0, 6.0));
            s.line((4.0, 12.0), (20.0, 12.0));
            s.line((4.0, 18.0), (20.0, 18.0));
        }
        I::Minus => s.line((5.0, 12.0), (19.0, 12.0)),
        I::Moon => {
            s.arc((11.5, 12.5), 8.5, 7.46, 262.54);
            s.arc((16.5, 7.5), 7.0, 60.68, 209.32);
        }
        I::More => {
            s.circle((5.0, 12.0), 0.01);
            s.circle((12.0, 12.0), 0.01);
            s.circle((19.0, 12.0), 0.01);
        }
        I::Pause => {
            s.line((9.0, 5.0), (9.0, 19.0));
            s.line((15.0, 5.0), (15.0, 19.0));
        }
        I::Play => {
            s.path(&[
                (6.462, 4.385),
                (18.923, 12.0),
                (6.462, 19.615),
                (6.462, 4.385),
            ]);
        }
        I::Plus => {
            s.line((12.0, 5.0), (12.0, 19.0));
            s.line((5.0, 12.0), (19.0, 12.0));
        }
        I::Redo => {
            s.path(&[(16.0, 5.0), (20.0, 9.0), (16.0, 13.0)]);
            s.line((20.0, 9.0), (9.0, 9.0));
            s.arc((9.0, 14.0), 5.0, 90.0, 270.0);
            s.line((9.0, 19.0), (15.0, 19.0));
        }
        I::Refresh => {
            s.arc((12.0, 12.0), 8.0, 0.0, 315.0);
            s.path(&[(17.657, 6.343), (20.0, 8.4), (20.0, 4.036)]);
            s.line((20.0, 8.4), (15.636, 8.4));
        }
        I::Search => {
            s.circle((10.652, 10.652), 6.402);
            s.line((15.853, 15.853), (19.75, 19.75));
        }
        I::Sort => {
            s.line((8.0, 4.0), (8.0, 20.0));
            s.path(&[(4.0, 8.0), (8.0, 4.0), (12.0, 8.0)]);
            s.line((16.0, 20.0), (16.0, 4.0));
            s.path(&[(12.0, 16.0), (16.0, 20.0), (20.0, 16.0)]);
        }
        I::Star => s.path(&[
            (12.0, 3.3),
            (14.35, 9.56),
            (21.04, 9.86),
            (15.8, 14.04),
            (17.58, 20.49),
            (12.0, 16.8),
            (6.42, 20.49),
            (8.2, 14.04),
            (2.96, 9.86),
            (9.65, 9.56),
            (12.0, 3.3),
        ]),
        I::Success => {
            s.circle((12.0, 12.0), 9.0);
            s.path(&[(7.909, 12.409), (10.773, 15.273), (16.091, 9.136)]);
        }
        I::Sun => {
            s.circle((12.0, 12.0), 4.0);
            // The eight directions at 45° steps, without trigonometry, which `no_std` lacks.
            const D: f32 = core::f32::consts::FRAC_1_SQRT_2;
            let rays = [
                (1.0, 0.0),
                (D, D),
                (0.0, 1.0),
                (-D, D),
                (-1.0, 0.0),
                (-D, -D),
                (0.0, -1.0),
                (D, -D),
            ];
            let mut ray = 0;
            while ray < rays.len() {
                let (dx, dy) = rays[ray];
                s.line(
                    (12.0 + 7.0 * dx, 12.0 + 7.0 * dy),
                    (12.0 + 9.0 * dx, 12.0 + 9.0 * dy),
                );
                ray += 1;
            }
        }
        I::Trash => {
            s.line((4.0, 6.0), (20.0, 6.0));
            s.path(&[(9.0, 6.0), (9.0, 4.0), (15.0, 4.0), (15.0, 6.0)]);
            s.line((6.0, 6.0), (6.0, 19.0));
            s.arc((8.0, 19.0), 2.0, 90.0, 180.0);
            s.line((8.0, 21.0), (16.0, 21.0));
            s.arc((16.0, 19.0), 2.0, 0.0, 90.0);
            s.line((18.0, 19.0), (18.0, 6.0));
            s.line((10.0, 10.5), (10.0, 16.5));
            s.line((14.0, 10.5), (14.0, 16.5));
        }
        I::Undo => {
            s.path(&[(8.0, 5.0), (4.0, 9.0), (8.0, 13.0)]);
            s.line((4.0, 9.0), (15.0, 9.0));
            s.arc((15.0, 14.0), 5.0, -90.0, 90.0);
            s.line((15.0, 19.0), (9.0, 19.0));
        }
        I::Unlock => {
            s.arc((12.0, 7.909), 3.682, 180.0, 360.0);
            s.line((8.318, 7.909), (8.318, 12.0));
            s.line((15.682, 7.909), (15.682, 8.727));
            s.line((12.0, 14.864), (12.0, 16.909));
            s.line((7.909, 12.0), (16.091, 12.0));
            s.arc((16.091, 14.455), 2.455, 270.0, 360.0);
            s.line((18.545, 14.455), (18.545, 17.727));
            s.arc((16.091, 17.727), 2.455, 0.0, 90.0);
            s.line((16.091, 20.182), (7.909, 20.182));
            s.arc((7.909, 17.727), 2.455, 90.0, 180.0);
            s.line((5.455, 17.727), (5.455, 14.455));
            s.arc((7.909, 14.455), 2.455, 180.0, 270.0);
        }
        I::Upload => {
            s.line((12.0, 16.0), (12.0, 5.0));
            s.path(&[(7.0, 10.0), (12.0, 5.0), (17.0, 10.0)]);
            s.tray();
        }
        I::User => {
            s.circle((12.0, 8.0), 4.0);
            s.arc((12.0, 21.0), 7.5, 180.0, 360.0);
        }
        I::Warning => {
            s.path(&[(12.0, 3.818), (21.0, 19.364), (3.0, 19.364), (12.0, 3.818)]);
            s.line((12.0, 9.545), (12.0, 13.636));
            s.circle((12.0, 16.909), 0.205);
        }
        I::Alert => {
            s.circle((12.0, 12.0), 9.0);
            s.line((12.0, 7.5), (12.0, 12.818));
            s.circle((12.0, 15.682), 0.205);
        }
        I::AngleBrackets => {
            s.path(&[(8.786, 5.571), (3.0, 12.0), (8.786, 18.429)]);
            s.path(&[(15.214, 5.571), (21.0, 12.0), (15.214, 18.429)]);
        }
        I::ArrowDownLeft => {
            s.path(&[(18.0, 6.0), (6.0, 18.0), (6.0, 11.333)]);
            s.line((6.0, 18.0), (12.667, 18.0));
        }
        I::ArrowUpRight => {
            s.path(&[(6.0, 18.0), (18.0, 6.0), (11.333, 6.0)]);
            s.line((18.0, 6.0), (18.0, 12.667));
        }
        I::Award => {
            s.circle((12.0, 9.429), 5.786);
            s.line((9.171, 14.571), (7.5, 21.0));
            s.line((14.829, 14.571), (16.5, 21.0));
        }
        I::Bold => {
            s.line((6.75, 3.75), (6.75, 20.25));
            s.line((6.75, 3.75), (12.0, 3.75));
            s.arc((12.0, 7.5), 3.75, 270.0, 450.0);
            s.line((6.75, 11.25), (12.75, 11.25));
            s.arc((12.75, 15.75), 4.5, 270.0, 450.0);
            s.line((6.75, 20.25), (12.75, 20.25));
        }
        I::Bookmark => {
            s.arc((8.0, 5.0), 2.0, 180.0, 270.0);
            s.line((8.0, 3.0), (16.0, 3.0));
            s.arc((16.0, 5.0), 2.0, 270.0, 360.0);
            s.path(&[
                (18.0, 5.0),
                (18.0, 21.0),
                (12.0, 16.5),
                (6.0, 21.0),
                (6.0, 5.0),
            ]);
        }
        I::Braces => {
            s.path(&[
                (9.464, 3.123),
                (6.927, 4.391),
                (6.927, 10.098),
                (4.391, 12.0),
                (6.927, 13.902),
                (6.927, 19.609),
                (9.464, 20.877),
            ]);
            s.path(&[
                (14.536, 3.123),
                (17.073, 4.391),
                (17.073, 10.098),
                (19.609, 12.0),
                (17.073, 13.902),
                (17.073, 19.609),
                (14.536, 20.877),
            ]);
        }
        I::Brackets => {
            s.path(&[
                (8.83, 3.757),
                (4.391, 3.757),
                (4.391, 20.243),
                (8.83, 20.243),
            ]);
            s.path(&[
                (15.17, 3.757),
                (19.609, 3.757),
                (19.609, 20.243),
                (15.17, 20.243),
            ]);
        }
        I::Callout => {
            s.circle((12.0, 7.875), 0.188);
            s.line((7.5, 3.0), (16.5, 3.0));
            s.arc((16.5, 7.5), 4.5, 270.0, 360.0);
            s.line((21.0, 7.5), (21.0, 16.5));
            s.arc((16.5, 16.5), 4.5, 0.0, 90.0);
            s.line((16.5, 21.0), (7.5, 21.0));
            s.arc((7.5, 16.5), 4.5, 90.0, 180.0);
            s.line((3.0, 16.5), (3.0, 7.5));
            s.arc((7.5, 7.5), 4.5, 180.0, 270.0);
            s.line((12.0, 11.25), (12.0, 16.5));
        }
        I::Card => {
            s.line((6.845, 4.391), (17.155, 4.391));
            s.arc((17.155, 6.845), 2.455, 270.0, 360.0);
            s.line((19.609, 6.845), (19.609, 17.155));
            s.arc((17.155, 17.155), 2.455, 0.0, 90.0);
            s.line((17.155, 19.609), (6.845, 19.609));
            s.arc((6.845, 17.155), 2.455, 90.0, 180.0);
            s.line((4.391, 17.155), (4.391, 6.845));
            s.arc((6.845, 6.845), 2.455, 180.0, 270.0);
            s.line((4.391, 9.464), (19.609, 9.464));
        }
        I::ChevronUpDown => {
            s.path(&[(6.0, 9.0), (12.0, 4.0), (18.0, 9.0)]);
            s.path(&[(6.0, 15.0), (12.0, 20.0), (18.0, 15.0)]);
        }
        I::ChevronsLeft => {
            s.path(&[(11.7, 6.0), (5.1, 12.0), (11.7, 18.0)]);
            s.path(&[(18.9, 6.0), (12.3, 12.0), (18.9, 18.0)]);
        }
        I::ChevronsRight => {
            s.path(&[(5.1, 6.0), (11.7, 12.0), (5.1, 18.0)]);
            s.path(&[(12.3, 6.0), (18.9, 12.0), (12.3, 18.0)]);
        }
        I::ClearResults => {
            s.line((3.0, 4.5), (19.5, 4.5));
            s.line((3.0, 10.5), (13.5, 10.5));
            s.line((3.0, 16.5), (9.0, 16.5));
            s.line((13.125, 14.625), (19.875, 21.375));
            s.line((13.125, 21.375), (19.875, 14.625));
        }
        I::Cloud => {
            s.arc((7.392, 13.44), 4.32, 90.0, 270.0);
            s.arc((12.0, 11.136), 5.184, 198.0, 342.0);
            s.arc((16.896, 13.656), 4.104, 270.0, 450.0);
            s.line((7.392, 17.76), (16.896, 17.76));
        }
        I::Code => {
            s.path(&[(7.5, 6.857), (3.0, 12.0), (7.5, 17.143)]);
            s.path(&[(16.5, 6.857), (21.0, 12.0), (16.5, 17.143)]);
            s.line((13.929, 4.929), (10.071, 19.071));
        }
        I::Coffee => {
            s.line((3.643, 10.714), (16.5, 10.714));
            s.path(&[
                (3.643, 10.714),
                (5.571, 19.714),
                (14.571, 19.714),
                (16.5, 10.714),
            ]);
            s.arc((17.143, 14.314), 2.829, 270.0, 450.0);
            s.path(&[(7.886, 6.857), (9.429, 4.286), (7.886, 1.714)]);
            s.path(&[(12.771, 6.857), (14.314, 4.286), (12.771, 1.714)]);
        }
        I::CollapseAll => {
            s.line((7.333, 8.0), (16.667, 8.0));
            s.arc((16.667, 10.667), 2.667, 270.0, 360.0);
            s.line((19.333, 10.667), (19.333, 17.333));
            s.arc((16.667, 17.333), 2.667, 0.0, 90.0);
            s.line((16.667, 20.0), (7.333, 20.0));
            s.arc((7.333, 17.333), 2.667, 90.0, 180.0);
            s.line((4.667, 17.333), (4.667, 10.667));
            s.arc((7.333, 10.667), 2.667, 180.0, 270.0);
            s.line((7.333, 4.0), (16.667, 4.0));
            s.line((8.667, 14.0), (15.333, 14.0));
        }
        I::CollapseDown => {
            s.path(&[(18.0, 6.0), (12.0, 12.0), (6.0, 6.0)]);
            s.line((6.0, 16.5), (18.0, 16.5));
        }
        I::CollapseLeft => {
            s.path(&[(18.0, 18.0), (12.0, 12.0), (18.0, 6.0)]);
            s.line((7.5, 6.0), (7.5, 18.0));
        }
        I::CollapseRight => {
            s.path(&[(6.0, 6.0), (12.0, 12.0), (6.0, 18.0)]);
            s.line((16.5, 6.0), (16.5, 18.0));
        }
        I::CollapseUp => {
            s.path(&[(6.0, 18.0), (12.0, 12.0), (18.0, 18.0)]);
            s.line((6.0, 7.5), (18.0, 7.5));
        }
        I::Commit => {
            s.circle((12.0, 12.0), 4.154);
            s.line((3.0, 12.0), (7.846, 12.0));
            s.line((16.154, 12.0), (21.0, 12.0));
        }
        I::Compare => {
            s.line((5.25, 3.75), (18.75, 3.75));
            s.arc((18.75, 6.0), 2.25, 270.0, 360.0);
            s.line((21.0, 6.0), (21.0, 18.0));
            s.arc((18.75, 18.0), 2.25, 0.0, 90.0);
            s.line((18.75, 20.25), (5.25, 20.25));
            s.arc((5.25, 18.0), 2.25, 90.0, 180.0);
            s.line((3.0, 18.0), (3.0, 6.0));
            s.arc((5.25, 6.0), 2.25, 180.0, 270.0);
            s.line((12.0, 3.75), (12.0, 20.25));
            s.line((6.75, 12.0), (8.25, 12.0));
            s.line((15.75, 12.0), (17.25, 12.0));
        }
        I::Containers => {
            // filled Rect { x: 16.730001, y: 21.380001, w: 3.1, h: 3.1 } radii [0.4, 0.4, 0.4, 0.4]
            s.line((4.294, 12.008), (7.363, 12.008));
            s.line((4.294, 13.543), (7.363, 13.543));
            s.line((4.294, 15.077), (7.363, 15.077));
            // filled Rect { x: 20.45, y: 21.380001, w: 3.1, h: 3.1 } radii [0.4, 0.4, 0.4, 0.4]
            s.line((10.465, 12.008), (13.535, 12.008));
            s.line((10.465, 13.543), (13.535, 13.543));
            s.line((10.465, 15.077), (13.535, 15.077));
            // filled Rect { x: 24.17, y: 21.380001, w: 3.1, h: 3.1 } radii [0.4, 0.4, 0.4, 0.4]
            s.line((16.637, 12.008), (19.706, 12.008));
            s.line((16.637, 13.543), (19.706, 13.543));
            s.line((16.637, 15.077), (19.706, 15.077));
            // filled Rect { x: 18.59, y: 17.660002, w: 3.1, h: 3.1 } radii [0.4, 0.4, 0.4, 0.4]
            s.line((7.38, 5.837), (10.449, 5.837));
            s.line((7.38, 7.371), (10.449, 7.371));
            s.line((7.38, 8.906), (10.449, 8.906));
            // filled Rect { x: 22.310001, y: 17.660002, w: 3.1, h: 3.1 } radii [0.4, 0.4, 0.4, 0.4]
            s.line((13.551, 5.837), (16.62, 5.837));
            s.line((13.551, 7.371), (16.62, 7.371));
            s.line((13.551, 8.906), (16.62, 8.906));
            s.line((3.0, 19.714), (21.0, 19.714));
        }
        I::Contrast => {
            s.circle((12.0, 12.0), 8.25);
            // The right half is filled with concentric arcs whose round ends stop at the
            // vertical edge.
            s.line((12.938, 4.748), (12.938, 19.252));
            s.arc((12.0, 12.0), 6.45, 278.36, 441.64);
            s.arc((12.0, 12.0), 5.2, 280.39, 439.61);
            s.arc((12.0, 12.0), 3.95, 283.73, 436.27);
            s.arc((12.0, 12.0), 2.7, 290.32, 429.68);
            s.arc((12.0, 12.0), 1.45, 310.29, 409.71);
        }
        I::Cube => {
            s.path(&[
                (12.0, 3.123),
                (19.609, 7.561),
                (19.609, 16.439),
                (12.0, 20.877),
                (4.391, 16.439),
                (4.391, 7.561),
                (12.0, 3.123),
            ]);
            s.path(&[(4.391, 7.561), (12.0, 12.0), (19.609, 7.561)]);
            s.line((12.0, 12.0), (12.0, 20.877));
        }
        I::Database => {
            s.path(&[
                (19.714, 5.571),
                (18.241, 7.385),
                (14.384, 8.506),
                (9.616, 8.506),
                (5.759, 7.385),
                (4.286, 5.571),
                (5.759, 3.758),
                (9.616, 2.637),
                (14.384, 2.637),
                (18.241, 3.758),
                (19.714, 5.571),
            ]);
            s.path(&[
                (19.714, 18.429),
                (19.337, 19.382),
                (18.241, 20.242),
                (16.534, 20.925),
                (14.384, 21.363),
                (12.0, 21.514),
                (9.616, 21.363),
                (7.466, 20.925),
                (5.759, 20.242),
                (4.663, 19.382),
                (4.286, 18.429),
            ]);
            s.line((4.286, 5.571), (4.286, 18.429));
            s.line((19.714, 5.571), (19.714, 18.429));
        }
        I::Details => {
            s.path(&[(3.75, 3.0), (7.5, 6.75), (3.75, 10.5)]);
            s.line((11.25, 6.75), (21.0, 6.75));
            s.line((11.25, 15.0), (21.0, 15.0));
            s.line((11.25, 20.25), (18.0, 20.25));
        }
        I::Diagram => {
            s.line((4.875, 3.0), (10.875, 3.0));
            s.arc((10.875, 4.875), 1.875, 270.0, 360.0);
            s.line((12.75, 4.875), (12.75, 8.625));
            s.arc((10.875, 8.625), 1.875, 0.0, 90.0);
            s.line((10.875, 10.5), (4.875, 10.5));
            s.arc((4.875, 8.625), 1.875, 90.0, 180.0);
            s.line((3.0, 8.625), (3.0, 4.875));
            s.arc((4.875, 4.875), 1.875, 180.0, 270.0);
            s.line((13.125, 13.5), (19.125, 13.5));
            s.arc((19.125, 15.375), 1.875, 270.0, 360.0);
            s.line((21.0, 15.375), (21.0, 19.125));
            s.arc((19.125, 19.125), 1.875, 0.0, 90.0);
            s.line((19.125, 21.0), (13.125, 21.0));
            s.arc((13.125, 19.125), 1.875, 90.0, 180.0);
            s.line((11.25, 19.125), (11.25, 15.375));
            s.arc((13.125, 15.375), 1.875, 180.0, 270.0);
            s.path(&[(7.875, 10.5), (7.875, 17.25), (11.25, 17.25)]);
        }
        I::Divider => {
            s.line((3.0, 12.0), (21.0, 12.0));
            s.line((6.75, 5.25), (17.25, 5.25));
            s.line((6.75, 18.75), (17.25, 18.75));
        }
        I::DownloadLine => {
            s.path(&[(12.0, 4.0), (12.0, 15.636), (7.636, 11.273)]);
            s.line((12.0, 15.636), (16.364, 11.273));
            s.line((4.727, 20.0), (19.273, 20.0));
        }
        I::Expand => {
            s.line((14.25, 9.75), (19.5, 4.5));
            s.path(&[(15.0, 4.5), (19.5, 4.5), (19.5, 9.0)]);
            s.line((9.75, 14.25), (4.5, 19.5));
            s.path(&[(9.0, 19.5), (4.5, 19.5), (4.5, 15.0)]);
        }
        I::ExpandAll => {
            s.line((6.75, 7.5), (17.25, 7.5));
            s.arc((17.25, 10.5), 3.0, 270.0, 360.0);
            s.line((20.25, 10.5), (20.25, 18.0));
            s.arc((17.25, 18.0), 3.0, 0.0, 90.0);
            s.line((17.25, 21.0), (6.75, 21.0));
            s.arc((6.75, 18.0), 3.0, 90.0, 180.0);
            s.line((3.75, 18.0), (3.75, 10.5));
            s.arc((6.75, 10.5), 3.0, 180.0, 270.0);
            s.line((6.75, 3.0), (17.25, 3.0));
            s.line((8.25, 14.25), (15.75, 14.25));
            s.line((12.0, 10.5), (12.0, 18.0));
        }
        I::FileArchive => {
            s.page();
            s.dot((10.0, 7.0));
            s.dot((12.0, 9.0));
            s.dot((10.0, 11.0));
            s.rounded((9.0, 13.5), (4.0, 4.5), 1.5);
        }
        I::FileAudio => {
            s.page();
            s.circle((11.0, 17.0), 1.5);
            s.line((12.5, 17.0), (12.5, 11.0));
            s.line((12.5, 11.0), (15.5, 12.5));
        }
        I::FileBinary => {
            s.page();
            // drawn 1.75 wide
            s.circle((8.625, 11.625), 0.375);
            s.circle((12.0, 11.625), 0.375);
            s.circle((15.375, 11.625), 0.375);
            s.circle((8.625, 15.75), 0.375);
            s.circle((12.0, 15.75), 0.375);
            s.circle((15.375, 15.75), 0.375);
        }
        I::FileCode => {
            s.page();
            s.path(&[(10.0, 12.0), (8.0, 14.5), (10.0, 17.0)]);
            s.path(&[(14.0, 12.0), (16.0, 14.5), (14.0, 17.0)]);
        }
        I::FileConfig => {
            s.page();
            s.circle((12.0, 14.5), 2.5);
            s.line((14.5, 14.5), (15.75, 14.5));
            s.line((13.77, 16.27), (14.65, 17.15));
            s.line((12.0, 17.0), (12.0, 18.25));
            s.line((10.23, 16.27), (9.35, 17.15));
            s.line((9.5, 14.5), (8.25, 14.5));
            s.line((10.23, 12.73), (9.35, 11.85));
            s.line((12.0, 12.0), (12.0, 10.75));
            s.line((13.77, 12.73), (14.65, 11.85));
        }
        I::FileData => {
            s.page();
            s.dot((9.0, 12.5));
            s.line((11.5, 12.5), (15.5, 12.5));
            s.dot((9.0, 16.5));
            s.line((11.5, 16.5), (14.0, 16.5));
        }
        I::FileDocker => {
            s.page();
            s.dot((10.5, 12.0));
            s.dot((13.5, 12.0));
            s.dot((9.0, 15.0));
            s.dot((12.0, 15.0));
            s.dot((15.0, 15.0));
            s.line((8.0, 18.0), (16.0, 18.0));
        }
        I::FileFont => {
            s.page();
            s.path(&[(8.5, 18.0), (12.0, 11.0), (15.5, 18.0)]);
            s.line((10.0, 15.5), (14.0, 15.5));
        }
        I::FileGit => {
            s.page();
            s.line((9.5, 10.0), (9.5, 15.0));
            s.circle((14.0, 12.0), 1.5);
            s.circle((9.5, 16.5), 1.5);
            s.arc((11.0, 13.5), 3.0, 0.0, 90.0);
        }
        I::FileImage => {
            s.page();
            s.path(&[
                (8.0, 17.5),
                (11.0, 14.5),
                (13.0, 16.5),
                (14.0, 15.5),
                (16.0, 17.5),
            ]);
            s.dot((14.0, 12.0));
        }
        I::FileInfo => {
            s.page();
            s.dot((12.0, 10.5));
            s.path(&[(11.0, 13.5), (12.0, 13.5), (12.0, 17.5)]);
            s.line((10.5, 17.5), (13.5, 17.5));
        }
        I::FileJson => {
            s.page();
            s.path(&[
                (10.5, 11.5),
                (9.5, 12.0),
                (9.5, 13.5),
                (8.5, 14.5),
                (9.5, 15.5),
                (9.5, 17.0),
                (10.5, 17.5),
            ]);
            s.path(&[
                (13.5, 11.5),
                (14.5, 12.0),
                (14.5, 13.5),
                (15.5, 14.5),
                (14.5, 15.5),
                (14.5, 17.0),
                (13.5, 17.5),
            ]);
        }
        I::FileKey => {
            s.page();
            s.circle((10.0, 12.5), 2.0);
            s.line((11.4, 13.9), (15.5, 18.0));
            s.line((14.0, 16.5), (15.5, 15.0));
        }
        I::FileLicense => {
            s.page();
            s.circle((12.0, 13.0), 2.5);
            s.line((10.5, 15.0), (9.5, 18.0));
            s.line((13.5, 15.0), (14.5, 18.0));
        }
        I::FileLock => {
            s.page();
            s.arc((12.0, 12.0), 2.0, 180.0, 360.0);
            s.line((10.0, 12.0), (10.0, 13.5));
            s.line((14.0, 12.0), (14.0, 13.5));
            s.rounded((8.5, 13.5), (7.0, 4.5), 1.0);
        }
        I::FileMarkdown => {
            s.page();
            s.line((11.0, 11.0), (10.25, 18.0));
            s.line((14.25, 11.0), (13.5, 18.0));
            s.line((8.25, 13.0), (16.0, 13.0));
            s.line((8.0, 16.0), (15.75, 16.0));
        }
        I::FileOpen => {
            s.path(&[(6.75, 3.0), (14.25, 3.0), (19.5, 8.25), (19.5, 18.75)]);
            s.arc((17.25, 18.75), 2.25, 0.0, 90.0);
            s.line((17.25, 21.0), (6.75, 21.0));
            s.arc((6.75, 18.75), 2.25, 90.0, 180.0);
            s.line((4.5, 18.75), (4.5, 5.25));
            s.arc((6.75, 5.25), 2.25, 180.0, 270.0);
            s.line((8.25, 17.25), (15.0, 10.5));
            s.path(&[(10.5, 10.5), (15.0, 10.5), (15.0, 15.0)]);
        }
        I::FilePackage => {
            s.page();
            s.polygon(&[
                (12.0, 11.0),
                (15.0, 12.75),
                (15.0, 16.25),
                (12.0, 18.0),
                (9.0, 16.25),
                (9.0, 12.75),
            ]);
            s.path(&[(9.0, 12.75), (12.0, 14.5), (15.0, 12.75)]);
            s.line((12.0, 14.5), (12.0, 18.0));
        }
        I::FilePlus => {
            s.path(&[(6.75, 3.0), (14.25, 3.0), (19.5, 8.25), (19.5, 18.75)]);
            s.arc((17.25, 18.75), 2.25, 0.0, 90.0);
            s.line((17.25, 21.0), (6.75, 21.0));
            s.arc((6.75, 18.75), 2.25, 90.0, 180.0);
            s.line((4.5, 18.75), (4.5, 5.25));
            s.arc((6.75, 5.25), 2.25, 180.0, 270.0);
            s.line((8.625, 13.5), (15.375, 13.5));
            s.line((12.0, 10.125), (12.0, 16.875));
        }
        I::FileShell => {
            s.page();
            s.path(&[(8.5, 12.0), (11.0, 14.5), (8.5, 17.0)]);
            s.line((12.5, 17.0), (15.5, 17.0));
        }
        I::FileText => {
            s.page();
            s.line((8.25, 9.75), (15.75, 9.75));
            s.line((8.25, 13.5), (15.75, 13.5));
            s.line((8.25, 17.25), (13.125, 17.25));
        }
        I::FileVideo => {
            s.page();
            s.polygon(&[(10.0, 11.5), (15.5, 14.5), (10.0, 17.5)]);
        }
        I::Files => {
            s.line((11.667, 7.667), (17.667, 7.667));
            s.arc((17.667, 10.333), 2.667, 270.0, 360.0);
            s.line((20.333, 10.333), (20.333, 18.333));
            s.arc((17.667, 18.333), 2.667, 0.0, 90.0);
            s.line((17.667, 21.0), (11.667, 21.0));
            s.arc((11.667, 18.333), 2.667, 90.0, 180.0);
            s.line((9.0, 18.333), (9.0, 10.333));
            s.arc((11.667, 10.333), 2.667, 180.0, 270.0);
            s.line((12.667, 12.667), (16.667, 12.667));
            s.line((12.667, 16.333), (15.0, 16.333));
            s.arc((6.333, 5.667), 2.667, 180.0, 270.0);
            s.line((6.333, 3.0), (15.667, 3.0));
            s.line((3.667, 5.667), (3.667, 16.333));
        }
        I::FloatingWindow => {
            s.line((6.462, 4.385), (17.538, 4.385));
            s.arc((17.538, 7.846), 3.462, 270.0, 360.0);
            s.line((21.0, 7.846), (21.0, 16.154));
            s.arc((17.538, 16.154), 3.462, 0.0, 90.0);
            s.line((17.538, 19.615), (6.462, 19.615));
            s.arc((6.462, 16.154), 3.462, 90.0, 180.0);
            s.line((3.0, 16.154), (3.0, 7.846));
            s.arc((6.462, 7.846), 3.462, 180.0, 270.0);
            s.line((8.885, 9.231), (15.115, 9.231));
            s.arc((15.115, 10.962), 1.731, 270.0, 360.0);
            s.line((16.846, 10.962), (16.846, 13.731));
            s.arc((15.115, 13.731), 1.731, 0.0, 90.0);
            s.line((15.115, 15.462), (8.885, 15.462));
            s.arc((8.885, 13.731), 1.731, 90.0, 180.0);
            s.line((7.154, 13.731), (7.154, 10.962));
            s.arc((8.885, 10.962), 1.731, 180.0, 270.0);
        }
        I::FolderOpen => {
            s.line((3.75, 16.05), (3.75, 7.95));
            s.arc((6.15, 7.95), 2.4, 180.0, 270.0);
            s.path(&[(6.15, 5.55), (9.75, 5.55), (11.55, 7.95), (17.85, 7.95)]);
            s.arc((17.85, 10.35), 2.4, 270.0, 360.0);
            s.line((20.25, 10.35), (20.25, 11.55));
            s.path(&[(7.05, 11.55), (20.55, 11.55), (17.85, 18.45), (6.15, 18.45)]);
            s.arc((6.15, 16.05), 2.4, 90.0, 180.0);
            s.line((7.05, 11.55), (4.23, 17.55));
        }
        I::FolderPlus => {
            s.arc((5.077, 6.462), 2.077, 180.0, 270.0);
            s.path(&[
                (5.077, 4.385),
                (9.231, 4.385),
                (12.0, 7.154),
                (18.923, 7.154),
            ]);
            s.arc((18.923, 9.231), 2.077, 270.0, 360.0);
            s.line((21.0, 9.231), (21.0, 17.538));
            s.arc((18.923, 17.538), 2.077, 0.0, 90.0);
            s.line((18.923, 19.615), (5.077, 19.615));
            s.arc((5.077, 17.538), 2.077, 90.0, 180.0);
            s.line((3.0, 17.538), (3.0, 6.462));
            s.line((8.885, 13.385), (15.115, 13.385));
            s.line((12.0, 10.269), (12.0, 16.5));
        }
        I::Folders => {
            s.line((6.15, 10.95), (17.85, 10.95));
            s.arc((17.85, 13.35), 2.4, 270.0, 360.0);
            s.line((20.25, 13.35), (20.25, 16.05));
            s.arc((17.85, 16.05), 2.4, 0.0, 90.0);
            s.line((17.85, 18.45), (6.15, 18.45));
            s.arc((6.15, 16.05), 2.4, 90.0, 180.0);
            s.line((3.75, 16.05), (3.75, 13.35));
            s.arc((6.15, 13.35), 2.4, 180.0, 270.0);
            s.line((6.15, 7.95), (17.85, 7.95));
            s.line((8.55, 5.55), (15.45, 5.55));
        }
        I::Font => {
            s.path(&[(3.643, 19.714), (12.0, 3.643), (20.357, 19.714)]);
            s.line((7.5, 13.929), (16.5, 13.929));
        }
        I::Format => {
            s.line((3.643, 6.214), (17.786, 6.214));
            s.line((8.786, 10.071), (20.357, 10.071));
            s.line((8.786, 13.929), (16.5, 13.929));
            s.line((3.643, 17.786), (12.643, 17.786));
        }
        I::Gear => {
            s.path(&[
                (18.295, 10.489),
                (20.92, 10.802),
                (20.92, 13.198),
                (18.295, 13.511),
                (17.52, 15.382),
                (19.155, 17.46),
                (17.46, 19.155),
                (15.382, 17.52),
                (13.511, 18.295),
                (13.198, 20.92),
                (10.802, 20.92),
                (10.489, 18.295),
                (8.618, 17.52),
                (6.54, 19.155),
                (4.845, 17.46),
                (6.48, 15.382),
                (5.705, 13.511),
                (3.08, 13.198),
                (3.08, 10.802),
                (5.705, 10.489),
                (6.48, 8.618),
                (4.846, 6.54),
                (6.54, 4.845),
                (8.618, 6.48),
                (10.489, 5.705),
                (10.802, 3.08),
                (13.198, 3.08),
                (13.511, 5.705),
                (15.382, 6.48),
                (17.46, 4.846),
                (19.155, 6.54),
                (17.52, 8.618),
                (18.295, 10.489),
            ]);
            s.circle((12.0, 12.0), 2.526);
        }
        I::GitBranch => {
            s.line((6.0, 3.0), (6.0, 15.0));
            s.circle((18.0, 6.0), 3.0);
            s.circle((6.0, 18.0), 3.0);
            s.arc((9.0, 9.0), 9.0, 0.0, 90.0);
        }
        I::Globe => {
            s.circle((12.0, 12.0), 9.0);
            s.arc((3.492, 12.0), 12.385, 313.39, 406.61);
            s.arc((20.508, 12.0), 12.385, 133.39, 226.61);
            s.line((3.0, 12.0), (21.0, 12.0));
        }
        I::Heading1 => {
            s.line((3.75, 3.75), (3.75, 20.25));
            s.line((11.25, 3.75), (11.25, 20.25));
            s.line((3.75, 12.0), (11.25, 12.0));
            s.line((18.0, 11.25), (18.0, 20.25));
            s.line((15.75, 13.5), (18.0, 11.25));
        }
        I::Heading2 => {
            s.line((3.75, 3.75), (3.75, 20.25));
            s.line((11.25, 3.75), (11.25, 20.25));
            s.line((3.75, 12.0), (11.25, 12.0));
            s.arc((18.0, 13.5), 2.25, 180.0, 405.0);
            s.path(&[(19.591, 15.091), (15.75, 20.25), (20.625, 20.25)]);
        }
        I::Heading3 => {
            s.line((3.75, 3.75), (3.75, 20.25));
            s.line((11.25, 3.75), (11.25, 20.25));
            s.line((3.75, 12.0), (11.25, 12.0));
            s.arc((18.0, 13.5), 2.25, 180.0, 450.0);
            s.arc((18.0, 18.0), 2.25, 270.0, 540.0);
        }
        I::Highlight => {
            s.path(&[(6.0, 15.75), (12.0, 3.0), (18.0, 15.75)]);
            s.line((8.625, 10.125), (15.375, 10.125));
            s.line((3.0, 20.625), (21.0, 20.625));
        }
        I::History => {
            s.arc((12.0, 12.0), 8.5, 225.0, 540.0);
            s.path(&[(5.99, 5.99), (3.5, 8.175), (3.5, 3.539)]);
            s.line((3.5, 8.175), (8.136, 8.175));
            s.path(&[(12.0, 7.325), (12.0, 12.0), (15.825, 14.55)]);
        }
        I::IgnoredFiles => {
            s.line((7.5, 3.0), (16.5, 3.0));
            s.arc((16.5, 5.25), 2.25, 270.0, 360.0);
            s.line((18.75, 5.25), (18.75, 18.75));
            s.arc((16.5, 18.75), 2.25, 0.0, 90.0);
            s.line((16.5, 21.0), (7.5, 21.0));
            s.arc((7.5, 18.75), 2.25, 90.0, 180.0);
            s.line((5.25, 18.75), (5.25, 5.25));
            s.arc((7.5, 5.25), 2.25, 180.0, 270.0);
            s.line((2.25, 20.25), (21.75, 3.75));
        }
        I::Image => {
            s.line((5.488, 3.643), (18.512, 3.643));
            s.arc((18.512, 6.131), 2.488, 270.0, 360.0);
            s.line((21.0, 6.131), (21.0, 17.869));
            s.arc((18.512, 17.869), 2.488, 0.0, 90.0);
            s.line((18.512, 20.357), (5.488, 20.357));
            s.arc((5.488, 17.869), 2.488, 90.0, 180.0);
            s.line((3.0, 17.869), (3.0, 6.131));
            s.arc((5.488, 6.131), 2.488, 180.0, 270.0);
            s.path(&[
                (3.0, 18.429),
                (9.429, 11.357),
                (14.571, 16.5),
                (17.143, 13.929),
                (21.0, 17.786),
            ]);
            // drawn 2 wide
            s.circle((15.857, 8.143), 0.622);
        }
        I::InfoLetter => {
            // drawn 2.4 wide
            s.circle((12.0, 4.286), 0.954);
            s.path(&[(9.429, 10.071), (12.0, 10.071), (12.0, 19.714)]);
            s.line((8.786, 19.714), (15.214, 19.714));
        }
        I::InlineMath => {
            s.line((3.75, 3.75), (3.75, 20.25));
            s.line((20.25, 3.75), (20.25, 20.25));
            s.line((8.25, 8.25), (15.75, 15.75));
            s.line((15.75, 8.25), (8.25, 15.75));
        }
        I::Italic => {
            s.line((10.5, 3.75), (18.0, 3.75));
            s.line((6.0, 20.25), (13.5, 20.25));
            s.line((14.25, 3.75), (9.75, 20.25));
        }
        I::Key => {
            s.circle((8.143, 8.143), 4.114);
            s.line((11.1, 11.1), (19.714, 19.714));
            s.line((16.5, 16.5), (19.071, 13.929));
        }
        I::KeyValue => {
            // drawn 2.4 wide
            s.circle((4.929, 8.143), 0.954);
            s.circle((4.929, 16.5), 0.954);
            s.line((10.714, 8.143), (19.714, 8.143));
            s.line((10.714, 16.5), (17.143, 16.5));
        }
        I::Keyboard => {
            s.line((6.0, 5.4), (18.0, 5.4));
            s.arc((18.0, 8.4), 3.0, 270.0, 360.0);
            s.line((21.0, 8.4), (21.0, 15.6));
            s.arc((18.0, 15.6), 3.0, 0.0, 90.0);
            s.line((18.0, 18.6), (6.0, 18.6));
            s.arc((6.0, 15.6), 3.0, 90.0, 180.0);
            s.line((3.0, 15.6), (3.0, 8.4));
            s.arc((6.0, 8.4), 3.0, 180.0, 270.0);
            // filled Rect { x: 16.75, y: 18.75, w: 1.5, h: 1.5 } radii [0.5, 0.5, 0.5, 0.5]
            s.line((6.45, 8.85), (6.75, 8.85));
            s.line((6.45, 9.15), (6.75, 9.15));
            // filled Rect { x: 19.75, y: 18.75, w: 1.5, h: 1.5 } radii [0.5, 0.5, 0.5, 0.5]
            s.line((10.05, 8.85), (10.35, 8.85));
            s.line((10.05, 9.15), (10.35, 9.15));
            // filled Rect { x: 22.75, y: 18.75, w: 1.5, h: 1.5 } radii [0.5, 0.5, 0.5, 0.5]
            s.line((13.65, 8.85), (13.95, 8.85));
            s.line((13.65, 9.15), (13.95, 9.15));
            // filled Rect { x: 25.75, y: 18.75, w: 1.5, h: 1.5 } radii [0.5, 0.5, 0.5, 0.5]
            s.line((17.25, 8.85), (17.55, 8.85));
            s.line((17.25, 9.15), (17.55, 9.15));
            // filled Rect { x: 16.75, y: 21.25, w: 1.5, h: 1.5 } radii [0.5, 0.5, 0.5, 0.5]
            s.line((6.45, 11.85), (6.75, 11.85));
            s.line((6.45, 12.15), (6.75, 12.15));
            // filled Rect { x: 19.75, y: 21.25, w: 1.5, h: 1.5 } radii [0.5, 0.5, 0.5, 0.5]
            s.line((10.05, 11.85), (10.35, 11.85));
            s.line((10.05, 12.15), (10.35, 12.15));
            // filled Rect { x: 22.75, y: 21.25, w: 1.5, h: 1.5 } radii [0.5, 0.5, 0.5, 0.5]
            s.line((13.65, 11.85), (13.95, 11.85));
            s.line((13.65, 12.15), (13.95, 12.15));
            // filled Rect { x: 25.75, y: 21.25, w: 1.5, h: 1.5 } radii [0.5, 0.5, 0.5, 0.5]
            s.line((17.25, 11.85), (17.55, 11.85));
            s.line((17.25, 12.15), (17.55, 12.15));
            s.line((8.4, 15.6), (15.6, 15.6));
        }
        I::Link => {
            s.arc((10.481, 13.519), 3.75, 225.0, 405.0);
            s.arc((6.769, 17.231), 3.75, 45.0, 225.0);
            s.line((9.42, 19.883), (13.133, 16.17));
            s.line((4.117, 14.58), (7.83, 10.867));
            s.arc((17.231, 6.769), 3.75, 225.0, 405.0);
            s.arc((13.519, 10.481), 3.75, 45.0, 225.0);
            s.line((16.17, 13.133), (19.883, 9.42));
            s.line((10.867, 7.83), (14.58, 4.117));
        }
        I::ListOrdered => {
            s.line((5.25, 3.0), (5.25, 9.75));
            s.line((3.563, 4.688), (5.25, 3.0));
            s.arc((5.25, 15.938), 1.688, 180.0, 405.0);
            s.path(&[(6.443, 17.131), (3.563, 21.0), (7.313, 21.0)]);
            s.line((10.5, 6.375), (21.0, 6.375));
            s.line((10.5, 17.625), (21.0, 17.625));
        }
        I::ListTree => {
            s.line((4.0, 6.667), (20.0, 6.667));
            s.line((6.667, 6.667), (6.667, 17.333));
            s.line((6.667, 12.0), (10.667, 12.0));
            s.line((6.667, 17.333), (10.667, 17.333));
            s.line((12.667, 12.0), (20.0, 12.0));
            s.line((12.667, 17.333), (20.0, 17.333));
        }
        I::Locate => {
            s.circle((12.0, 12.0), 8.0);
            s.line((12.0, 4.0), (12.0, 8.364));
            s.line((12.0, 20.0), (12.0, 15.636));
            s.line((4.0, 12.0), (8.364, 12.0));
            s.line((20.0, 12.0), (15.636, 12.0));
        }
        I::LockKeyhole => {
            s.arc((12.0, 7.909), 3.682, 180.0, 360.0);
            s.line((8.318, 7.909), (8.318, 12.205));
            s.line((15.682, 7.909), (15.682, 12.205));
            s.line((12.0, 14.864), (12.0, 16.909));
            s.line((8.114, 12.205), (15.886, 12.205));
            s.arc((15.886, 14.659), 2.455, 270.0, 360.0);
            s.line((18.341, 14.659), (18.341, 17.523));
            s.arc((15.886, 17.523), 2.455, 0.0, 90.0);
            s.line((15.886, 19.977), (8.114, 19.977));
            s.arc((8.114, 17.523), 2.455, 90.0, 180.0);
            s.line((5.659, 17.523), (5.659, 14.659));
            s.arc((8.114, 14.659), 2.455, 180.0, 270.0);
        }
        I::Markdown => {
            s.line((6.0, 5.4), (18.0, 5.4));
            s.arc((18.0, 8.4), 3.0, 270.0, 360.0);
            s.line((21.0, 8.4), (21.0, 15.6));
            s.arc((18.0, 15.6), 3.0, 0.0, 90.0);
            s.line((18.0, 18.6), (6.0, 18.6));
            s.arc((6.0, 15.6), 3.0, 90.0, 180.0);
            s.line((3.0, 15.6), (3.0, 8.4));
            s.arc((6.0, 8.4), 3.0, 180.0, 270.0);
            s.path(&[
                (6.6, 15.0),
                (6.6, 9.0),
                (9.3, 12.3),
                (12.0, 9.0),
                (12.0, 15.0),
            ]);
            s.line((16.2, 9.0), (16.2, 15.0));
            s.path(&[(14.1, 12.9), (16.2, 15.0), (18.3, 12.9)]);
        }
        I::Modules => {
            s.line((5.354, 3.692), (8.954, 3.692));
            s.arc((8.954, 5.354), 1.662, 270.0, 360.0);
            s.line((10.615, 5.354), (10.615, 8.954));
            s.arc((8.954, 8.954), 1.662, 0.0, 90.0);
            s.line((8.954, 10.615), (5.354, 10.615));
            s.arc((5.354, 8.954), 1.662, 90.0, 180.0);
            s.line((3.692, 8.954), (3.692, 5.354));
            s.arc((5.354, 5.354), 1.662, 180.0, 270.0);
            s.line((15.046, 3.692), (18.646, 3.692));
            s.arc((18.646, 5.354), 1.662, 270.0, 360.0);
            s.line((20.308, 5.354), (20.308, 8.954));
            s.arc((18.646, 8.954), 1.662, 0.0, 90.0);
            s.line((18.646, 10.615), (15.046, 10.615));
            s.arc((15.046, 8.954), 1.662, 90.0, 180.0);
            s.line((13.385, 8.954), (13.385, 5.354));
            s.arc((15.046, 5.354), 1.662, 180.0, 270.0);
            s.line((5.354, 13.385), (8.954, 13.385));
            s.arc((8.954, 15.046), 1.662, 270.0, 360.0);
            s.line((10.615, 15.046), (10.615, 18.646));
            s.arc((8.954, 18.646), 1.662, 0.0, 90.0);
            s.line((8.954, 20.308), (5.354, 20.308));
            s.arc((5.354, 18.646), 1.662, 90.0, 180.0);
            s.line((3.692, 18.646), (3.692, 15.046));
            s.arc((5.354, 15.046), 1.662, 180.0, 270.0);
            s.line((15.046, 13.385), (18.646, 13.385));
            s.arc((18.646, 15.046), 1.662, 270.0, 360.0);
            s.line((20.308, 15.046), (20.308, 18.646));
            s.arc((18.646, 18.646), 1.662, 0.0, 90.0);
            s.line((18.646, 20.308), (15.046, 20.308));
            s.arc((15.046, 18.646), 1.662, 90.0, 180.0);
            s.line((13.385, 18.646), (13.385, 15.046));
            s.arc((15.046, 15.046), 1.662, 180.0, 270.0);
        }
        I::MusicNote => {
            s.path(&[(13.929, 17.143), (13.929, 3.643), (19.714, 6.214)]);
            // drawn 3.4 wide
            s.circle((9.686, 17.786), 1.783);
        }
        I::PanelBottom => {
            s.line((6.724, 4.552), (17.276, 4.552));
            s.arc((17.276, 8.276), 3.724, 270.0, 360.0);
            s.line((21.0, 8.276), (21.0, 15.724));
            s.arc((17.276, 15.724), 3.724, 0.0, 90.0);
            s.line((17.276, 19.448), (6.724, 19.448));
            s.arc((6.724, 15.724), 3.724, 90.0, 180.0);
            s.line((3.0, 15.724), (3.0, 8.276));
            s.arc((6.724, 8.276), 3.724, 180.0, 270.0);
            s.line((3.0, 14.483), (21.0, 14.483));
        }
        I::PanelBottomToEditor => {
            s.line((6.724, 4.552), (17.276, 4.552));
            s.arc((17.276, 8.276), 3.724, 270.0, 360.0);
            s.line((21.0, 8.276), (21.0, 15.724));
            s.arc((17.276, 15.724), 3.724, 0.0, 90.0);
            s.line((17.276, 19.448), (6.724, 19.448));
            s.arc((6.724, 15.724), 3.724, 90.0, 180.0);
            s.line((3.0, 15.724), (3.0, 8.276));
            s.arc((6.724, 8.276), 3.724, 180.0, 270.0);
            s.line((3.0, 14.483), (21.0, 14.483));
            s.line((11.69, 14.483), (11.69, 7.655));
            s.path(&[(8.586, 10.759), (11.69, 7.655), (14.793, 10.759)]);
        }
        I::PanelRight => {
            s.line((6.724, 4.552), (17.276, 4.552));
            s.arc((17.276, 8.276), 3.724, 270.0, 360.0);
            s.line((21.0, 8.276), (21.0, 15.724));
            s.arc((17.276, 15.724), 3.724, 0.0, 90.0);
            s.line((17.276, 19.448), (6.724, 19.448));
            s.arc((6.724, 15.724), 3.724, 90.0, 180.0);
            s.line((3.0, 15.724), (3.0, 8.276));
            s.arc((6.724, 8.276), 3.724, 180.0, 270.0);
            s.line((14.793, 4.552), (14.793, 19.448));
        }
        I::PanelRightToEditor => {
            s.line((6.724, 4.552), (17.276, 4.552));
            s.arc((17.276, 8.276), 3.724, 270.0, 360.0);
            s.line((21.0, 8.276), (21.0, 15.724));
            s.arc((17.276, 15.724), 3.724, 0.0, 90.0);
            s.line((17.276, 19.448), (6.724, 19.448));
            s.arc((6.724, 15.724), 3.724, 90.0, 180.0);
            s.line((3.0, 15.724), (3.0, 8.276));
            s.arc((6.724, 8.276), 3.724, 180.0, 270.0);
            s.line((14.793, 4.552), (14.793, 19.448));
            s.line((14.793, 11.69), (6.724, 11.69));
            s.path(&[(9.828, 8.586), (6.724, 11.69), (9.828, 14.793)]);
        }
        I::Pin => {
            s.line((8.0, 3.0), (16.0, 3.0));
            s.path(&[
                (9.5, 3.0),
                (9.5, 9.0),
                (6.0, 14.0),
                (18.0, 14.0),
                (14.5, 9.0),
                (14.5, 3.0),
            ]);
            s.line((12.0, 14.0), (12.0, 21.0));
        }
        I::PlaySquare => {
            s.line((5.488, 4.286), (18.512, 4.286));
            s.arc((18.512, 6.774), 2.488, 270.0, 360.0);
            s.line((21.0, 6.774), (21.0, 17.226));
            s.arc((18.512, 17.226), 2.488, 0.0, 90.0);
            s.line((18.512, 19.714), (5.488, 19.714));
            s.arc((5.488, 17.226), 2.488, 90.0, 180.0);
            s.line((3.0, 17.226), (3.0, 6.774));
            s.arc((5.488, 6.774), 2.488, 180.0, 270.0);
            s.line((9.429, 8.143), (9.429, 15.857));
            s.path(&[(9.429, 8.143), (16.5, 12.0), (9.429, 15.857)]);
        }
        I::Prompt => {
            s.path(&[(3.643, 6.214), (9.429, 12.0), (3.643, 17.786)]);
            s.line((13.286, 17.786), (20.357, 17.786));
        }
        I::Quote => {
            s.line((3.75, 3.75), (3.75, 20.25));
            s.line((9.0, 6.75), (21.0, 6.75));
            s.line((9.0, 12.0), (21.0, 12.0));
            s.line((9.0, 17.25), (17.25, 17.25));
        }
        I::Regex => {
            s.line((14.571, 4.929), (14.571, 13.929));
            s.line((10.674, 7.179), (18.468, 11.679));
            s.line((10.674, 11.679), (18.468, 7.179));
            // drawn 2.75 wide
            s.circle((7.5, 17.143), 0.964);
        }
        I::Replace => {
            s.line((20.25, 3.0), (15.0, 3.0));
            s.arc((15.0, 6.0), 3.0, 180.0, 270.0);
            s.line((12.0, 6.0), (12.0, 16.5));
            s.line((8.625, 13.125), (12.0, 16.5));
            s.line((15.375, 13.125), (12.0, 16.5));
            s.line((6.0, 10.5), (18.0, 10.5));
            s.arc((18.0, 13.5), 3.0, 270.0, 360.0);
            s.line((21.0, 13.5), (21.0, 18.0));
            s.arc((18.0, 18.0), 3.0, 0.0, 90.0);
            s.line((18.0, 21.0), (6.0, 21.0));
            s.arc((6.0, 18.0), 3.0, 90.0, 180.0);
            s.line((3.0, 18.0), (3.0, 13.5));
            s.arc((6.0, 13.5), 3.0, 180.0, 270.0);
        }
        I::ReplaceAll => {
            s.line((20.25, 3.0), (15.0, 3.0));
            s.arc((15.0, 6.0), 3.0, 180.0, 270.0);
            s.line((12.0, 6.0), (12.0, 15.0));
            s.line((8.625, 11.625), (12.0, 15.0));
            s.line((15.375, 11.625), (12.0, 15.0));
            s.line((6.0, 9.0), (18.0, 9.0));
            s.arc((18.0, 12.0), 3.0, 270.0, 360.0);
            s.line((21.0, 12.0), (21.0, 15.0));
            s.arc((18.0, 15.0), 3.0, 0.0, 90.0);
            s.line((18.0, 18.0), (6.0, 18.0));
            s.arc((6.0, 15.0), 3.0, 90.0, 180.0);
            s.line((3.0, 15.0), (3.0, 12.0));
            s.arc((6.0, 12.0), 3.0, 180.0, 270.0);
            s.line((6.0, 21.75), (18.0, 21.75));
        }
        I::ReturnKey => {
            s.path(&[(19.0, 5.7), (19.0, 14.8), (5.0, 14.8), (8.5, 11.3)]);
            s.line((5.0, 14.8), (8.5, 18.3));
        }
        I::Rollback => {
            s.path(&[
                (20.0, 20.0),
                (20.0, 12.0),
                (18.4, 9.6),
                (16.0, 8.8),
                (4.0, 8.8),
                (8.8, 4.0),
            ]);
            s.line((4.0, 8.8), (8.8, 13.6));
        }
        I::Server => {
            s.line((5.483, 4.552), (18.517, 4.552));
            s.arc((18.517, 7.034), 2.483, 270.0, 360.0);
            s.line((21.0, 7.034), (21.0, 8.276));
            s.arc((18.517, 8.276), 2.483, 0.0, 90.0);
            s.line((18.517, 10.759), (5.483, 10.759));
            s.arc((5.483, 8.276), 2.483, 90.0, 180.0);
            s.line((3.0, 8.276), (3.0, 7.034));
            s.arc((5.483, 7.034), 2.483, 180.0, 270.0);
            s.line((5.483, 13.241), (18.517, 13.241));
            s.arc((18.517, 15.724), 2.483, 270.0, 360.0);
            s.line((21.0, 15.724), (21.0, 16.966));
            s.arc((18.517, 16.966), 2.483, 0.0, 90.0);
            s.line((18.517, 19.448), (5.483, 19.448));
            s.arc((5.483, 16.966), 2.483, 90.0, 180.0);
            s.line((3.0, 16.966), (3.0, 15.724));
            s.arc((5.483, 15.724), 2.483, 180.0, 270.0);
            s.line((7.345, 7.655), (10.448, 7.655));
            s.line((7.345, 16.345), (10.448, 16.345));
        }
        I::Settings => {
            s.line((3.0, 7.846), (6.462, 7.846));
            s.circle((9.231, 7.846), 2.769);
            s.line((12.0, 7.846), (21.0, 7.846));
            s.line((3.0, 16.154), (12.692, 16.154));
            s.circle((15.462, 16.154), 2.769);
            s.line((18.231, 16.154), (21.0, 16.154));
        }
        I::Shrink => {
            s.line((19.5, 4.5), (14.25, 9.75));
            s.path(&[(18.75, 9.75), (14.25, 9.75), (14.25, 5.25)]);
            s.line((4.5, 19.5), (9.75, 14.25));
            s.path(&[(5.25, 14.25), (9.75, 14.25), (9.75, 18.75)]);
        }
        I::Sidebar => {
            s.line((6.724, 4.552), (17.276, 4.552));
            s.arc((17.276, 8.276), 3.724, 270.0, 360.0);
            s.line((21.0, 8.276), (21.0, 15.724));
            s.arc((17.276, 15.724), 3.724, 0.0, 90.0);
            s.line((17.276, 19.448), (6.724, 19.448));
            s.arc((6.724, 15.724), 3.724, 90.0, 180.0);
            s.line((3.0, 15.724), (3.0, 8.276));
            s.arc((6.724, 8.276), 3.724, 180.0, 270.0);
            s.line((9.207, 4.552), (9.207, 19.448));
        }
        I::SidebarCollapsed => {
            s.line((6.724, 4.552), (17.276, 4.552));
            s.arc((17.276, 8.276), 3.724, 270.0, 360.0);
            s.line((21.0, 8.276), (21.0, 15.724));
            s.arc((17.276, 15.724), 3.724, 0.0, 90.0);
            s.line((17.276, 19.448), (6.724, 19.448));
            s.arc((6.724, 15.724), 3.724, 90.0, 180.0);
            s.line((3.0, 15.724), (3.0, 8.276));
            s.arc((6.724, 8.276), 3.724, 180.0, 270.0);
            s.line((7.966, 8.897), (7.966, 15.103));
        }
        I::Sigma => {
            s.path(&[
                (19.5, 3.75),
                (5.25, 3.75),
                (13.5, 12.0),
                (5.25, 20.25),
                (19.5, 20.25),
            ]);
        }
        I::SingleColumn => {
            s.line((6.724, 4.552), (17.276, 4.552));
            s.arc((17.276, 8.276), 3.724, 270.0, 360.0);
            s.line((21.0, 8.276), (21.0, 15.724));
            s.arc((17.276, 15.724), 3.724, 0.0, 90.0);
            s.line((17.276, 19.448), (6.724, 19.448));
            s.arc((6.724, 15.724), 3.724, 90.0, 180.0);
            s.line((3.0, 15.724), (3.0, 8.276));
            s.arc((6.724, 8.276), 3.724, 180.0, 270.0);
            s.line((3.0, 11.69), (21.0, 11.69));
        }
        I::Sparkle => {
            s.arc((18.231, 5.769), 7.615, 90.0, 180.0);
            s.arc((3.0, 5.769), 7.615, 0.0, 90.0);
            s.arc((3.0, 21.0), 7.615, 270.0, 360.0);
            s.arc((18.231, 21.0), 7.615, 180.0, 270.0);
            s.arc((21.0, 3.0), 3.462, 90.0, 180.0);
            s.arc((14.077, 3.0), 3.462, 0.0, 90.0);
            s.arc((14.077, 9.923), 3.462, 270.0, 360.0);
            s.arc((21.0, 9.923), 3.462, 180.0, 270.0);
        }
        I::SplitView => {
            s.line((6.724, 4.552), (17.276, 4.552));
            s.arc((17.276, 8.276), 3.724, 270.0, 360.0);
            s.line((21.0, 8.276), (21.0, 15.724));
            s.arc((17.276, 15.724), 3.724, 0.0, 90.0);
            s.line((17.276, 19.448), (6.724, 19.448));
            s.arc((6.724, 15.724), 3.724, 90.0, 180.0);
            s.line((3.0, 15.724), (3.0, 8.276));
            s.arc((6.724, 8.276), 3.724, 180.0, 270.0);
            s.line((11.69, 4.552), (11.69, 19.448));
        }
        I::SquareCheck => {
            s.line((7.5, 3.0), (16.5, 3.0));
            s.arc((16.5, 7.5), 4.5, 270.0, 360.0);
            s.line((21.0, 7.5), (21.0, 16.5));
            s.arc((16.5, 16.5), 4.5, 0.0, 90.0);
            s.line((16.5, 21.0), (7.5, 21.0));
            s.arc((7.5, 16.5), 4.5, 90.0, 180.0);
            s.line((3.0, 16.5), (3.0, 7.5));
            s.arc((7.5, 7.5), 4.5, 180.0, 270.0);
            s.path(&[(7.5, 12.375), (10.5, 15.375), (16.5, 9.0)]);
        }
        I::Stop => {
            s.path(&[
                (5.077, 5.077),
                (18.923, 5.077),
                (18.923, 18.923),
                (5.077, 18.923),
                (5.077, 5.077),
            ]);
        }
        I::Strikethrough => {
            s.arc((12.0, 7.875), 4.125, 90.0, 324.0);
            s.arc((12.0, 16.125), 4.125, 270.0, 504.0);
            s.line((3.0, 12.0), (21.0, 12.0));
        }
        I::SymbolField => {
            s.circle((12.0, 12.0), 7.609);
            // drawn 2.4 wide
            s.circle((12.0, 12.0), 0.941);
        }
        I::Symlink => {
            s.path(&[(5.0, 19.0), (19.0, 5.0), (9.375, 5.0)]);
            s.line((19.0, 5.0), (19.0, 14.625));
        }
        I::Sync => {
            s.arc((12.0, 12.0), 8.0, 180.0, 315.0);
            s.path(&[(17.657, 6.343), (20.0, 8.444), (20.0, 4.0)]);
            s.line((20.0, 8.444), (15.556, 8.444));
            s.arc((12.0, 12.0), 8.0, 0.0, 135.0);
            s.path(&[(6.343, 17.657), (4.0, 15.556), (4.0, 20.0)]);
            s.line((4.0, 15.556), (8.444, 15.556));
        }
        I::Table => {
            s.path(&[
                (3.643, 4.286),
                (20.357, 4.286),
                (20.357, 19.714),
                (3.643, 19.714),
                (3.643, 4.286),
            ]);
            s.line((3.643, 10.071), (20.357, 10.071));
            s.line((3.643, 15.214), (20.357, 15.214));
            s.line((10.714, 4.286), (10.714, 19.714));
        }
        I::TableOfContents => {
            s.line((3.0, 5.25), (21.0, 5.25));
            s.line((8.25, 9.75), (21.0, 9.75));
            s.line((3.0, 14.25), (21.0, 14.25));
            s.line((8.25, 18.75), (21.0, 18.75));
        }
        I::Tag => {
            s.path(&[(3.0, 12.0), (9.0, 5.25), (18.0, 5.25)]);
            s.arc((18.0, 7.5), 2.25, 270.0, 360.0);
            s.line((20.25, 7.5), (20.25, 16.5));
            s.arc((18.0, 16.5), 2.25, 0.0, 90.0);
            s.path(&[(18.0, 18.75), (9.0, 18.75), (3.0, 12.0)]);
            s.circle((9.75, 12.0), 1.35);
        }
        I::Terminal => {
            s.line((6.724, 4.552), (17.276, 4.552));
            s.arc((17.276, 8.276), 3.724, 270.0, 360.0);
            s.line((21.0, 8.276), (21.0, 15.724));
            s.arc((17.276, 15.724), 3.724, 0.0, 90.0);
            s.line((17.276, 19.448), (6.724, 19.448));
            s.arc((6.724, 15.724), 3.724, 90.0, 180.0);
            s.line((3.0, 15.724), (3.0, 8.276));
            s.arc((6.724, 8.276), 3.724, 180.0, 270.0);
            s.path(&[(7.345, 8.897), (10.448, 12.0), (7.345, 15.103)]);
            s.line((12.31, 15.103), (16.655, 15.103));
        }
        I::Text => {
            s.line((3.757, 5.659), (20.243, 5.659));
            s.line((3.757, 12.0), (20.243, 12.0));
            s.line((3.757, 18.341), (14.536, 18.341));
        }
        I::UploadLine => {
            s.line((12.0, 4.0), (12.0, 15.636));
            s.line((12.0, 4.0), (7.636, 8.364));
            s.line((12.0, 4.0), (16.364, 8.364));
            s.line((4.727, 20.0), (19.273, 20.0));
        }
        I::WholeWord => {
            s.circle((8.5, 11.5), 2.5);
            s.line((11.0, 9.0), (11.0, 14.0));
            s.line((13.0, 5.0), (13.0, 14.0));
            s.circle((15.5, 11.5), 2.5);
            s.path(&[(4.0, 16.0), (4.0, 19.0), (20.0, 19.0), (20.0, 16.0)]);
        }
        I::WindowMaximize => {
            s.path(&[
                (4.0, 4.0),
                (20.0, 4.0),
                (20.0, 20.0),
                (4.0, 20.0),
                (4.0, 4.0),
            ]);
        }
        I::WindowRestore => {
            s.path(&[
                (4.0, 7.2),
                (16.8, 7.2),
                (16.8, 20.0),
                (4.0, 20.0),
                (4.0, 7.2),
            ]);
            s.path(&[
                (7.2, 7.2),
                (7.2, 4.0),
                (20.0, 4.0),
                (20.0, 16.8),
                (16.8, 16.8),
            ]);
        }
        I::Worktree => {
            s.line((6.188, 3.938), (9.188, 3.938));
            s.arc((9.188, 6.188), 2.25, 270.0, 360.0);
            s.line((11.438, 6.188), (11.438, 9.188));
            s.arc((9.188, 9.188), 2.25, 0.0, 90.0);
            s.line((9.188, 11.438), (6.188, 11.438));
            s.arc((6.188, 9.188), 2.25, 90.0, 180.0);
            s.line((3.938, 9.188), (3.938, 6.188));
            s.arc((6.188, 6.188), 2.25, 180.0, 270.0);
            s.line((14.813, 12.563), (17.813, 12.563));
            s.arc((17.813, 14.813), 2.25, 270.0, 360.0);
            s.line((20.063, 14.813), (20.063, 17.813));
            s.arc((17.813, 17.813), 2.25, 0.0, 90.0);
            s.line((17.813, 20.063), (14.813, 20.063));
            s.arc((14.813, 17.813), 2.25, 90.0, 180.0);
            s.line((12.563, 17.813), (12.563, 14.813));
            s.arc((14.813, 14.813), 2.25, 180.0, 270.0);
            s.line((7.688, 11.438), (7.688, 14.063));
            s.arc((9.938, 14.063), 2.25, 90.0, 180.0);
            s.line((9.938, 16.313), (12.563, 16.313));
        }
        I::Zipper => {
            s.line((5.488, 3.0), (18.512, 3.0));
            s.arc((18.512, 5.488), 2.488, 270.0, 360.0);
            s.line((21.0, 5.488), (21.0, 18.512));
            s.arc((18.512, 18.512), 2.488, 0.0, 90.0);
            s.line((18.512, 21.0), (5.488, 21.0));
            s.arc((5.488, 18.512), 2.488, 90.0, 180.0);
            s.line((3.0, 18.512), (3.0, 5.488));
            s.arc((5.488, 5.488), 2.488, 180.0, 270.0);
            s.line((10.457, 3.0), (12.0, 3.0));
            s.line((10.457, 6.214), (13.543, 6.214));
            s.line((10.457, 9.429), (13.543, 9.429));
            // filled Rect { x: 20.45, y: 22.775, w: 3.1, h: 3.4875 } radii [0.75, 0.75, 0.75, 0.75]
            s.line((10.465, 14.323), (13.535, 14.323));
            s.line((10.465, 15.56), (13.535, 15.56));
            s.line((10.465, 16.797), (13.535, 16.797));
            s.line((10.465, 18.035), (13.535, 18.035));
        }
        I::AlarmClock => {
            s.circle((12.0, 13.0), 7.5);
            s.path(&[(12.0, 9.5), (12.0, 13.0), (14.5, 14.5)]);
            s.line((3.0, 6.0), (6.0, 3.0));
            s.line((18.0, 3.0), (21.0, 6.0));
            s.line((6.7, 18.3), (5.0, 20.5));
            s.line((17.3, 18.3), (19.0, 20.5));
        }
        I::AlignCenter => {
            s.line((4.0, 6.0), (20.0, 6.0));
            s.line((7.0, 10.0), (17.0, 10.0));
            s.line((4.0, 14.0), (20.0, 14.0));
            s.line((7.0, 18.0), (17.0, 18.0));
        }
        I::AlignJustify => {
            s.line((4.0, 6.0), (20.0, 6.0));
            s.line((4.0, 10.0), (20.0, 10.0));
            s.line((4.0, 14.0), (20.0, 14.0));
            s.line((4.0, 18.0), (20.0, 18.0));
        }
        I::AlignLeft => {
            s.line((4.0, 6.0), (20.0, 6.0));
            s.line((4.0, 10.0), (14.0, 10.0));
            s.line((4.0, 14.0), (20.0, 14.0));
            s.line((4.0, 18.0), (14.0, 18.0));
        }
        I::AlignRight => {
            s.line((4.0, 6.0), (20.0, 6.0));
            s.line((10.0, 10.0), (20.0, 10.0));
            s.line((4.0, 14.0), (20.0, 14.0));
            s.line((10.0, 18.0), (20.0, 18.0));
        }
        I::Archive => {
            s.rounded((3.0, 4.0), (18.0, 5.0), 2.0);
            s.line((5.0, 9.0), (5.0, 18.0));
            s.arc((7.0, 18.0), 2.0, 90.0, 180.0);
            s.line((7.0, 20.0), (17.0, 20.0));
            s.arc((17.0, 18.0), 2.0, 0.0, 90.0);
            s.line((19.0, 18.0), (19.0, 9.0));
            s.line((10.0, 13.0), (14.0, 13.0));
        }

        I::ArrowLeftRight => {
            s.line((4.0, 8.0), (20.0, 8.0));
            s.path(&[(16.0, 4.0), (20.0, 8.0), (16.0, 12.0)]);
            s.line((20.0, 16.0), (4.0, 16.0));
            s.path(&[(8.0, 12.0), (4.0, 16.0), (8.0, 20.0)]);
        }
        I::Asterisk => {
            s.line((12.0, 4.0), (12.0, 20.0));
            s.line((5.07, 8.0), (18.93, 16.0));
            s.line((5.07, 16.0), (18.93, 8.0));
        }
        I::AtSign => {
            s.circle((12.0, 12.0), 3.5);
            s.line((15.5, 8.5), (15.5, 13.0));
            s.arc((18.0, 13.0), 2.5, 0.0, 180.0);
            s.line((20.5, 13.0), (20.5, 12.0));
            s.arc((12.0, 12.0), 8.5, 55.0, 360.0);
        }
        I::Ban => {
            s.circle((12.0, 12.0), 9.0);
            s.line((5.64, 5.64), (18.36, 18.36));
        }
        I::Battery => {
            s.rounded((3.0, 7.0), (15.5, 10.0), 2.0);
            s.line((21.0, 10.5), (21.0, 13.5));
        }
        I::BatteryLow => {
            s.rounded((3.0, 7.0), (15.5, 10.0), 2.0);
            s.line((21.0, 10.5), (21.0, 13.5));
            s.line((7.0, 10.5), (7.0, 13.5));
        }
        I::BellOff => {
            s.arc((12.0, 10.0), 6.0, 180.0, 360.0);
            s.line((6.0, 10.0), (6.0, 15.0));
            s.line((18.0, 10.0), (18.0, 15.0));
            s.path(&[(6.0, 15.0), (4.0, 17.5), (20.0, 17.5), (18.0, 15.0)]);
            s.arc((12.0, 18.5), 2.0, 30.0, 150.0);
            s.line((4.0, 4.0), (20.0, 20.0));
        }
        I::Bluetooth => {
            s.path(&[
                (7.0, 7.5),
                (17.0, 16.5),
                (12.0, 21.0),
                (12.0, 3.0),
                (17.0, 7.5),
                (7.0, 16.5),
            ]);
        }
        I::Brush => {
            s.line((20.49, 3.51), (15.18, 8.82));
            s.polygon(&[(13.06, 6.70), (17.30, 10.94), (14.47, 13.77), (10.23, 9.53)]);
            s.path(&[
                (10.23, 9.53),
                (7.40, 12.35),
                (4.93, 19.07),
                (11.65, 16.60),
                (14.47, 13.77),
            ]);
        }
        I::Bug => {
            s.rounded((7.0, 8.0), (10.0, 13.0), 5.0);
            s.arc((12.0, 8.0), 3.0, 180.0, 360.0);
            s.line((9.0, 3.0), (10.3, 5.5));
            s.line((15.0, 3.0), (13.7, 5.5));
            s.line((3.0, 13.5), (7.0, 13.5));
            s.line((17.0, 13.5), (21.0, 13.5));
            s.line((7.5, 10.0), (4.5, 7.5));
            s.line((16.5, 10.0), (19.5, 7.5));
            s.line((7.5, 17.5), (4.5, 20.0));
            s.line((16.5, 17.5), (19.5, 20.0));
            s.line((12.0, 11.5), (12.0, 21.0));
        }
        I::Building => {
            s.rounded((5.0, 3.0), (14.0, 18.0), 2.0);
            s.dot((9.5, 7.5));
            s.dot((14.5, 7.5));
            s.dot((9.5, 11.5));
            s.dot((14.5, 11.5));
            s.path(&[(10.0, 21.0), (10.0, 16.5), (14.0, 16.5), (14.0, 21.0)]);
        }
        I::CalendarCheck => {
            s.rounded((3.0, 5.0), (18.0, 16.0), 2.0);
            s.line((3.0, 10.0), (21.0, 10.0));
            s.line((8.0, 3.0), (8.0, 7.0));
            s.line((16.0, 3.0), (16.0, 7.0));
            s.path(&[(8.5, 15.0), (11.0, 17.5), (15.5, 12.5)]);
        }

        I::Camera => {
            s.rounded((3.0, 7.0), (18.0, 13.0), 2.0);
            s.path(&[(8.0, 7.0), (9.5, 4.0), (14.5, 4.0), (16.0, 7.0)]);
            s.circle((12.0, 13.5), 3.5);
        }
        I::Circle => {
            s.circle((12.0, 12.0), 9.0);
        }
        I::Clipboard => {
            s.line((8.5, 5.0), (7.0, 5.0));
            s.arc((7.0, 7.0), 2.0, 180.0, 270.0);
            s.line((5.0, 7.0), (5.0, 19.0));
            s.arc((7.0, 19.0), 2.0, 90.0, 180.0);
            s.line((7.0, 21.0), (17.0, 21.0));
            s.arc((17.0, 19.0), 2.0, 0.0, 90.0);
            s.line((19.0, 19.0), (19.0, 7.0));
            s.arc((17.0, 7.0), 2.0, 270.0, 360.0);
            s.line((17.0, 5.0), (15.5, 5.0));
            s.rounded((8.5, 3.0), (7.0, 4.0), 1.0);
        }
        I::ClipboardCheck => {
            s.line((8.5, 5.0), (7.0, 5.0));
            s.arc((7.0, 7.0), 2.0, 180.0, 270.0);
            s.line((5.0, 7.0), (5.0, 19.0));
            s.arc((7.0, 19.0), 2.0, 90.0, 180.0);
            s.line((7.0, 21.0), (17.0, 21.0));
            s.arc((17.0, 19.0), 2.0, 0.0, 90.0);
            s.line((19.0, 19.0), (19.0, 7.0));
            s.arc((17.0, 7.0), 2.0, 270.0, 360.0);
            s.line((17.0, 5.0), (15.5, 5.0));
            s.rounded((8.5, 3.0), (7.0, 4.0), 1.0);
            s.path(&[(9.0, 14.0), (11.0, 16.0), (15.0, 12.0)]);
        }
        I::CloudRain => {
            s.arc((7.5, 10.5), 4.5, 90.0, 268.94);
            s.arc((12.0, 8.0), 5.0, 203.57, 348.48);
            s.arc((17.0, 11.0), 4.0, 268.56, 450.0);
            s.line((7.5, 15.0), (17.0, 15.0));
            s.line((8.0, 18.0), (7.0, 21.0));
            s.line((12.0, 18.0), (11.0, 21.0));
            s.line((16.0, 18.0), (15.0, 21.0));
        }
        I::Compass => {
            s.circle((12.0, 12.0), 9.0);
            s.polygon(&[(15.5, 8.5), (13.5, 13.5), (8.5, 15.5), (10.5, 10.5)]);
        }
        I::Cpu => {
            s.rounded((6.0, 6.0), (12.0, 12.0), 2.0);
            s.rounded((9.5, 9.5), (5.0, 5.0), 1.0);
            s.line((10.0, 3.0), (10.0, 6.0));
            s.line((14.0, 3.0), (14.0, 6.0));
            s.line((10.0, 18.0), (10.0, 21.0));
            s.line((14.0, 18.0), (14.0, 21.0));
            s.line((3.0, 10.0), (6.0, 10.0));
            s.line((3.0, 14.0), (6.0, 14.0));
            s.line((18.0, 10.0), (21.0, 10.0));
            s.line((18.0, 14.0), (21.0, 14.0));
        }
        I::CreditCard => {
            s.rounded((2.5, 5.0), (19.0, 14.0), 2.0);
            s.line((2.5, 9.5), (21.5, 9.5));
            s.line((6.0, 15.0), (9.0, 15.0));
        }
        I::Crop => {
            s.path(&[(6.0, 2.5), (6.0, 18.0), (21.5, 18.0)]);
            s.path(&[(2.5, 6.0), (18.0, 6.0), (18.0, 21.5)]);
        }
        I::DollarSign => {
            s.line((12.0, 3.0), (12.0, 21.0));
            s.line((17.0, 6.5), (10.0, 6.5));
            s.arc((10.0, 9.25), 2.75, 90.0, 270.0);
            s.line((10.0, 12.0), (14.0, 12.0));
            s.arc((14.0, 14.75), 2.75, -90.0, 90.0);
            s.line((14.0, 17.5), (7.0, 17.5));
        }
        I::Droplet => {
            s.arc((12.0, 14.5), 6.5, 327.2, 572.8);
            s.line((17.46, 10.98), (12.0, 2.5));
            s.line((6.54, 10.98), (12.0, 2.5));
        }
        I::Eraser => {
            s.polygon(&[(3.0, 14.0), (11.49, 5.51), (17.14, 11.17), (8.66, 19.66)]);
            s.line((6.54, 10.46), (12.19, 16.12));
            s.line((8.66, 19.66), (21.0, 19.66));
        }
        I::FastForward => {
            s.polygon(&[(3.0, 5.5), (12.0, 12.0), (3.0, 18.5)]);
            s.polygon(&[(12.0, 5.5), (21.0, 12.0), (12.0, 18.5)]);
        }
        I::Film => {
            s.rounded((3.0, 3.0), (18.0, 18.0), 2.0);
            s.line((7.5, 3.0), (7.5, 21.0));
            s.line((16.5, 3.0), (16.5, 21.0));
            s.line((3.0, 7.5), (7.5, 7.5));
            s.line((3.0, 12.0), (7.5, 12.0));
            s.line((3.0, 16.5), (7.5, 16.5));
            s.line((16.5, 7.5), (21.0, 7.5));
            s.line((16.5, 12.0), (21.0, 12.0));
            s.line((16.5, 16.5), (21.0, 16.5));
        }
        I::Flag => {
            s.line((5.0, 3.0), (5.0, 21.0));
            s.path(&[
                (5.0, 4.0),
                (19.0, 4.0),
                (16.0, 8.5),
                (19.0, 13.0),
                (5.0, 13.0),
            ]);
        }
        I::Flame => {
            s.arc((12.0, 15.0), 6.0, -15.0, 195.0);
            s.line((17.8, 13.45), (11.0, 2.5));
            s.line((6.2, 13.45), (11.0, 2.5));
            s.arc((12.0, 17.0), 2.5, 332.96, 567.04);
            s.line((14.23, 15.86), (12.0, 11.5));
            s.line((9.77, 15.86), (12.0, 11.5));
        }
        I::Gift => {
            s.rounded((3.0, 8.0), (18.0, 4.5), 1.5);
            s.path(&[(5.0, 12.5), (5.0, 19.0)]);
            s.arc((7.0, 19.0), 2.0, 90.0, 180.0);
            s.line((7.0, 21.0), (17.0, 21.0));
            s.arc((17.0, 19.0), 2.0, 0.0, 90.0);
            s.line((19.0, 19.0), (19.0, 12.5));
            s.line((12.0, 8.0), (12.0, 21.0));
            s.arc((9.5, 5.5), 2.5, 90.0, 270.0);
            s.line((9.5, 3.0), (12.0, 8.0));
            s.arc((14.5, 5.5), 2.5, -90.0, 90.0);
            s.line((14.5, 3.0), (12.0, 8.0));
        }
        I::GripHorizontal => {
            s.dot((5.0, 9.0));
            s.dot((12.0, 9.0));
            s.dot((19.0, 9.0));
            s.dot((5.0, 15.0));
            s.dot((12.0, 15.0));
            s.dot((19.0, 15.0));
        }
        I::GripVertical => {
            s.dot((9.0, 5.0));
            s.dot((15.0, 5.0));
            s.dot((9.0, 12.0));
            s.dot((15.0, 12.0));
            s.dot((9.0, 19.0));
            s.dot((15.0, 19.0));
        }
        I::HardDrive => {
            s.path(&[(3.0, 14.0), (6.0, 5.0), (18.0, 5.0), (21.0, 14.0)]);
            s.rounded((3.0, 12.0), (18.0, 8.0), 2.0);
            s.dot((7.0, 16.0));
            s.dot((10.5, 16.0));
        }
        I::Hash => {
            s.line((10.154, 4.0), (8.308, 20.0));
            s.line((16.308, 4.0), (14.462, 20.0));
            s.line((4.615, 8.923), (20.0, 8.923));
            s.line((4.0, 15.077), (19.385, 15.077));
        }
        I::Headphones => {
            s.arc((12.0, 13.0), 8.5, 180.0, 360.0);
            s.rounded((3.5, 13.0), (4.5, 7.0), 2.0);
            s.rounded((16.0, 13.0), (4.5, 7.0), 2.0);
        }
        I::Hourglass => {
            s.line((5.5, 3.0), (18.5, 3.0));
            s.line((5.5, 21.0), (18.5, 21.0));
            s.path(&[
                (7.0, 3.0),
                (7.0, 7.0),
                (12.0, 12.0),
                (17.0, 7.0),
                (17.0, 3.0),
            ]);
            s.path(&[
                (7.0, 21.0),
                (7.0, 17.0),
                (12.0, 12.0),
                (17.0, 17.0),
                (17.0, 21.0),
            ]);
        }
        I::Inbox => {
            s.rounded((3.0, 4.0), (18.0, 16.0), 2.0);
            s.path(&[
                (3.0, 13.0),
                (8.0, 13.0),
                (9.5, 15.5),
                (14.5, 15.5),
                (16.0, 13.0),
                (21.0, 13.0),
            ]);
        }
        I::Indent => {
            s.line((4.0, 5.0), (20.0, 5.0));
            s.line((11.0, 10.0), (20.0, 10.0));
            s.line((11.0, 14.0), (20.0, 14.0));
            s.line((4.0, 19.0), (20.0, 19.0));
            s.path(&[(4.0, 9.0), (7.0, 12.0), (4.0, 15.0)]);
        }
        I::Infinity => {
            s.arc((7.05, 12.0), 3.5, 45.0, 315.0);
            s.arc((16.95, 12.0), 3.5, 225.0, 495.0);
            s.line((9.525, 9.525), (14.475, 14.475));
            s.line((9.525, 14.475), (14.475, 9.525));
        }
        I::Laptop => {
            s.rounded((4.0, 5.0), (16.0, 11.0), 2.0);
            s.line((3.0, 19.0), (21.0, 19.0));
        }
        I::Layers => {
            s.polygon(&[(12.0, 3.0), (21.0, 8.0), (12.0, 13.0), (3.0, 8.0)]);
            s.path(&[(3.0, 12.0), (12.0, 17.0), (21.0, 12.0)]);
            s.path(&[(3.0, 16.0), (12.0, 21.0), (21.0, 16.0)]);
        }
        I::Leaf => {
            s.arc((17.8, 15.8), 12.0, 169.4, 280.6);
            s.arc((8.2, 6.2), 12.0, -10.6, 100.6);
            s.line((3.5, 20.5), (14.0, 10.0));
        }
        I::Lightbulb => {
            s.arc((12.0, 9.0), 6.0, 135.0, 405.0);
            s.path(&[(7.76, 13.24), (9.0, 17.0), (15.0, 17.0), (16.24, 13.24)]);
            s.line((10.0, 20.5), (14.0, 20.5));
        }
        I::Loader => {
            s.arc((12.0, 12.0), 9.0, -90.0, 210.0);
        }
        I::LogIn => {
            s.line((14.0, 4.0), (18.0, 4.0));
            s.arc((18.0, 6.0), 2.0, 270.0, 360.0);
            s.line((20.0, 6.0), (20.0, 18.0));
            s.arc((18.0, 18.0), 2.0, 0.0, 90.0);
            s.line((18.0, 20.0), (14.0, 20.0));
            s.line((4.0, 12.0), (15.0, 12.0));
            s.path(&[(11.0, 8.0), (15.0, 12.0), (11.0, 16.0)]);
        }
        I::LogOut => {
            s.line((10.0, 4.0), (6.0, 4.0));
            s.arc((6.0, 6.0), 2.0, 180.0, 270.0);
            s.line((4.0, 6.0), (4.0, 18.0));
            s.arc((6.0, 18.0), 2.0, 90.0, 180.0);
            s.line((6.0, 20.0), (10.0, 20.0));
            s.line((9.0, 12.0), (20.0, 12.0));
            s.path(&[(16.0, 8.0), (20.0, 12.0), (16.0, 16.0)]);
        }
        I::Map => {
            s.polygon(&[
                (3.0, 6.0),
                (9.0, 3.5),
                (15.0, 6.0),
                (21.0, 3.5),
                (21.0, 18.0),
                (15.0, 20.5),
                (9.0, 18.0),
                (3.0, 20.5),
            ]);
            s.line((9.0, 3.5), (9.0, 18.0));
            s.line((15.0, 6.0), (15.0, 20.5));
        }
        I::MapPin => {
            s.arc((12.0, 9.5), 7.0, 144.31, 395.69);
            s.line((17.69, 13.58), (12.0, 21.5));
            s.line((6.31, 13.58), (12.0, 21.5));
            s.circle((12.0, 9.5), 2.5);
        }
        I::MessageCircle => {
            s.arc((12.0, 11.5), 8.5, 150.0, 480.0);
            s.path(&[(4.64, 15.75), (3.5, 20.5), (7.75, 18.86)]);
        }
        I::MessageSquare => {
            s.line((5.0, 4.0), (19.0, 4.0));
            s.arc((19.0, 6.0), 2.0, 270.0, 360.0);
            s.line((21.0, 6.0), (21.0, 15.0));
            s.arc((19.0, 15.0), 2.0, 0.0, 90.0);
            s.path(&[(19.0, 17.0), (7.5, 17.0), (3.0, 21.0), (3.0, 6.0)]);
            s.arc((5.0, 6.0), 2.0, 180.0, 270.0);
        }
        I::Mic => {
            s.rounded((9.0, 3.0), (6.0, 11.0), 3.0);
            s.arc((12.0, 11.0), 6.0, 0.0, 180.0);
            s.line((12.0, 17.0), (12.0, 21.0));
            s.line((9.0, 21.0), (15.0, 21.0));
        }
        I::MicOff => {
            s.rounded((9.0, 3.0), (6.0, 11.0), 3.0);
            s.arc((12.0, 11.0), 6.0, 0.0, 180.0);
            s.line((12.0, 17.0), (12.0, 21.0));
            s.line((9.0, 21.0), (15.0, 21.0));
            s.line((4.0, 4.0), (20.0, 20.0));
        }
        I::MinusCircle => {
            s.circle((12.0, 12.0), 9.0);
            s.line((8.0, 12.0), (16.0, 12.0));
        }
        I::Monitor => {
            s.rounded((3.0, 4.0), (18.0, 12.0), 2.0);
            s.line((12.0, 16.0), (12.0, 20.0));
            s.line((8.0, 20.0), (16.0, 20.0));
        }
        I::Mouse => {
            s.rounded((6.0, 3.0), (12.0, 18.0), 6.0);
            s.line((12.0, 7.0), (12.0, 10.0));
        }
        I::Move => {
            s.line((12.0, 3.0), (12.0, 21.0));
            s.line((3.0, 12.0), (21.0, 12.0));
            s.path(&[(9.0, 6.0), (12.0, 3.0), (15.0, 6.0)]);
            s.path(&[(9.0, 18.0), (12.0, 21.0), (15.0, 18.0)]);
            s.path(&[(6.0, 9.0), (3.0, 12.0), (6.0, 15.0)]);
            s.path(&[(18.0, 9.0), (21.0, 12.0), (18.0, 15.0)]);
        }
        I::Music => {
            s.circle((6.5, 18.0), 2.5);
            s.circle((16.5, 16.0), 2.5);
            s.line((9.0, 18.0), (9.0, 5.0));
            s.line((19.0, 16.0), (19.0, 3.0));
            s.line((9.0, 5.0), (19.0, 3.0));
        }
        I::Navigation => {
            s.polygon(&[(4.0, 11.0), (20.0, 4.0), (13.0, 20.0), (11.0, 13.0)]);
        }
        I::Outdent => {
            s.line((4.0, 5.0), (20.0, 5.0));
            s.line((11.0, 10.0), (20.0, 10.0));
            s.line((11.0, 14.0), (20.0, 14.0));
            s.line((4.0, 19.0), (20.0, 19.0));
            s.path(&[(7.0, 9.0), (4.0, 12.0), (7.0, 15.0)]);
        }
        I::Package => {
            s.path(&[(4.0, 8.0), (6.5, 4.0), (17.5, 4.0), (20.0, 8.0)]);
            s.rounded((4.0, 8.0), (16.0, 12.0), 2.0);
            s.line((12.0, 4.0), (12.0, 8.0));
            s.path(&[(10.0, 8.0), (10.0, 12.0), (14.0, 12.0), (14.0, 8.0)]);
        }
        I::Palette => {
            s.arc((12.0, 12.0), 9.0, 70.0, 380.0);
            s.arc((19.2, 19.2), 4.31, 163.04, 286.96);
            s.dot((7.5, 12.0));
            s.dot((9.0, 8.0));
            s.dot((13.0, 6.5));
            s.dot((16.5, 9.0));
        }
        I::Paperclip => {
            s.line((13.77, 8.11), (8.46, 13.41));
            s.arc((9.88, 14.83), 2.0, 45.0, 225.0);
            s.line((11.29, 16.24), (18.01, 9.53));
            s.arc((15.54, 7.05), 3.5, 225.0, 405.0);
            s.line((13.06, 4.58), (5.28, 12.35));
            s.arc((8.46, 15.54), 4.5, 45.0, 225.0);
            s.line((11.65, 18.72), (17.3, 13.06));
        }
        I::PenTool => {
            s.polygon(&[
                (12.0, 3.0),
                (18.0, 11.5),
                (15.5, 17.0),
                (8.5, 17.0),
                (6.0, 11.5),
            ]);
            s.line((12.0, 3.0), (12.0, 9.5));
            s.circle((12.0, 11.5), 2.0);
            s.rounded((8.0, 17.0), (8.0, 4.0), 1.5);
        }
        I::Percent => {
            s.line((19.0, 5.0), (5.0, 19.0));
            s.circle((7.0, 7.0), 2.5);
            s.circle((17.0, 17.0), 2.5);
        }
        I::Phone => {
            s.arc((20.0, 4.0), 16.53, 93.47, 176.53);
            s.arc((20.0, 4.0), 13.42, 116.57, 153.43);
            s.path(&[(3.5, 5.0), (4.5, 3.5), (8.0, 3.0), (10.5, 7.5), (8.0, 10.0)]);
            s.path(&[
                (19.0, 20.5),
                (20.5, 19.5),
                (21.0, 16.0),
                (16.5, 13.5),
                (14.0, 16.0),
            ]);
        }
        I::Pipette => {
            s.path(&[(4.5, 19.5), (4.5, 17.38), (12.63, 9.25)]);
            s.path(&[(4.5, 19.5), (6.62, 19.5), (14.75, 11.37)]);
            s.line((10.86, 7.48), (16.52, 13.14));
            s.line((12.28, 8.89), (16.17, 5.0));
            s.line((15.11, 11.72), (19.0, 7.83));
            s.arc((17.58, 6.42), 2.0, 225.0, 405.0);
        }
        I::PlusCircle => {
            s.circle((12.0, 12.0), 9.0);
            s.line((12.0, 8.0), (12.0, 16.0));
            s.line((8.0, 12.0), (16.0, 12.0));
        }
        I::Power => {
            s.arc((12.0, 13.0), 8.0, -60.0, 240.0);
            s.line((12.0, 3.0), (12.0, 12.0));
        }
        I::Printer => {
            s.path(&[(7.0, 8.0), (7.0, 4.0), (17.0, 4.0), (17.0, 8.0)]);
            s.line((7.0, 17.0), (5.0, 17.0));
            s.arc((5.0, 15.0), 2.0, 90.0, 180.0);
            s.line((3.0, 15.0), (3.0, 10.0));
            s.arc((5.0, 10.0), 2.0, 180.0, 270.0);
            s.line((5.0, 8.0), (19.0, 8.0));
            s.arc((19.0, 10.0), 2.0, 270.0, 360.0);
            s.line((21.0, 10.0), (21.0, 15.0));
            s.arc((19.0, 15.0), 2.0, 0.0, 90.0);
            s.line((19.0, 17.0), (17.0, 17.0));
            s.polygon(&[(7.0, 13.0), (17.0, 13.0), (17.0, 20.0), (7.0, 20.0)]);
        }
        I::Receipt => {
            s.arc((7.0, 5.0), 2.0, 180.0, 270.0);
            s.line((7.0, 3.0), (17.0, 3.0));
            s.arc((17.0, 5.0), 2.0, 270.0, 360.0);
            s.line((19.0, 5.0), (19.0, 21.0));
            s.path(&[
                (19.0, 21.0),
                (16.67, 19.5),
                (14.33, 21.0),
                (12.0, 19.5),
                (9.67, 21.0),
                (7.33, 19.5),
                (5.0, 21.0),
            ]);
            s.line((5.0, 21.0), (5.0, 5.0));
            s.line((9.0, 8.0), (15.0, 8.0));
            s.line((9.0, 12.0), (15.0, 12.0));
            s.line((9.0, 16.0), (12.5, 16.0));
        }
        I::Repeat => {
            s.line((4.0, 12.0), (4.0, 10.0));
            s.arc((7.0, 10.0), 3.0, 180.0, 270.0);
            s.line((7.0, 7.0), (20.0, 7.0));
            s.path(&[(16.5, 3.5), (20.0, 7.0), (16.5, 10.5)]);
            s.line((20.0, 12.0), (20.0, 14.0));
            s.arc((17.0, 14.0), 3.0, 0.0, 90.0);
            s.line((17.0, 17.0), (4.0, 17.0));
            s.path(&[(7.5, 13.5), (4.0, 17.0), (7.5, 20.5)]);
        }
        I::Rewind => {
            s.polygon(&[(12.0, 5.5), (3.0, 12.0), (12.0, 18.5)]);
            s.polygon(&[(21.0, 5.5), (12.0, 12.0), (21.0, 18.5)]);
        }
        I::Rocket => {
            s.arc((18.66, 12.97), 9.0, 225.0, 278.13);
            s.arc((11.03, 5.34), 9.0, 351.87, 405.0);
            s.line((12.3, 6.61), (7.21, 11.7));
            s.line((17.39, 11.7), (12.3, 16.79));
            s.line((7.21, 11.7), (12.3, 16.79));
            s.path(&[(10.18, 8.73), (5.09, 8.73), (2.54, 11.28), (6.78, 12.12)]);
            s.path(&[
                (15.27, 13.82),
                (15.27, 18.91),
                (12.72, 21.46),
                (11.88, 17.22),
            ]);
            s.circle((14.85, 9.15), 1.8);
            s.line((7.63, 16.37), (4.66, 19.34));
        }
        I::RotateCcw => {
            s.arc((12.0, 12.0), 8.0, -135.0, 160.0);
            s.path(&[(4.0, 3.5), (4.0, 8.5), (9.0, 8.5)]);
            s.line((6.34, 6.34), (4.0, 8.5));
        }
        I::Rss => {
            s.dot((5.5, 18.5));
            s.arc((5.0, 19.0), 7.5, 270.0, 360.0);
            s.arc((5.0, 19.0), 14.0, 270.0, 360.0);
        }
        I::Save => {
            s.path(&[(6.0, 4.0), (16.0, 4.0), (20.0, 8.0), (20.0, 18.0)]);
            s.arc((18.0, 18.0), 2.0, 0.0, 90.0);
            s.line((18.0, 20.0), (6.0, 20.0));
            s.arc((6.0, 18.0), 2.0, 90.0, 180.0);
            s.line((4.0, 18.0), (4.0, 6.0));
            s.arc((6.0, 6.0), 2.0, 180.0, 270.0);
            s.path(&[(8.0, 4.0), (8.0, 8.0), (14.0, 8.0)]);
            s.path(&[(7.5, 20.0), (7.5, 14.0), (16.5, 14.0), (16.5, 20.0)]);
        }
        I::Scissors => {
            s.circle((6.0, 6.0), 3.0);
            s.circle((6.0, 18.0), 3.0);
            s.line((8.12, 15.88), (20.0, 4.0));
            s.line((8.12, 8.12), (10.8, 10.8));
            s.line((13.6, 13.6), (20.0, 20.0));
        }
        I::Send => {
            s.polygon(&[(21.0, 3.0), (3.0, 10.5), (10.5, 13.5), (13.5, 21.0)]);
            s.line((10.5, 13.5), (21.0, 3.0));
        }
        I::Share => {
            s.circle((18.0, 5.5), 2.5);
            s.circle((6.0, 12.0), 2.5);
            s.circle((18.0, 18.5), 2.5);
            s.line((8.2, 10.81), (15.8, 6.69));
            s.line((8.2, 13.19), (15.8, 17.31));
        }
        I::Shield => {
            s.path(&[
                (4.5, 11.5),
                (4.5, 6.0),
                (12.0, 3.0),
                (19.5, 6.0),
                (19.5, 11.5),
            ]);
            s.arc((10.35, 11.5), 9.15, 0.0, 80.1);
            s.arc((13.65, 11.5), 9.15, 99.9, 180.0);
        }
        I::ShieldCheck => {
            s.path(&[
                (4.5, 11.5),
                (4.5, 6.0),
                (12.0, 3.0),
                (19.5, 6.0),
                (19.5, 11.5),
            ]);
            s.arc((10.35, 11.5), 9.15, 0.0, 80.1);
            s.arc((13.65, 11.5), 9.15, 99.9, 180.0);
            s.path(&[(8.5, 12.0), (11.0, 14.5), (15.5, 9.5)]);
        }
        I::ShoppingBag => {
            s.rounded((4.0, 8.0), (16.0, 13.0), 2.0);
            s.arc((12.0, 8.0), 4.0, 180.0, 360.0);
        }
        I::ShoppingCart => {
            s.path(&[
                (2.5, 3.5),
                (5.0, 3.5),
                (7.5, 15.0),
                (18.0, 15.0),
                (20.5, 7.0),
                (6.0, 7.0),
            ]);
            s.circle((9.0, 19.5), 1.5);
            s.circle((17.0, 19.5), 1.5);
        }
        I::Shuffle => {
            s.path(&[(4.0, 7.0), (7.0, 7.0), (15.0, 17.0), (20.0, 17.0)]);
            s.path(&[(17.0, 14.0), (20.0, 17.0), (17.0, 20.0)]);
            s.path(&[(4.0, 17.0), (7.0, 17.0), (15.0, 7.0), (20.0, 7.0)]);
            s.path(&[(17.0, 4.0), (20.0, 7.0), (17.0, 10.0)]);
        }
        I::SkipBack => {
            s.line((5.0, 5.0), (5.0, 19.0));
            s.polygon(&[(19.0, 5.0), (9.0, 12.0), (19.0, 19.0)]);
        }
        I::SkipForward => {
            s.polygon(&[(5.0, 5.0), (15.0, 12.0), (5.0, 19.0)]);
            s.line((19.0, 5.0), (19.0, 19.0));
        }
        I::Smartphone => {
            s.rounded((6.5, 3.0), (11.0, 18.0), 2.0);
            s.line((11.0, 17.5), (13.0, 17.5));
        }
        I::Smile => {
            s.circle((12.0, 12.0), 9.0);
            s.arc((12.0, 11.0), 5.0, 37.0, 143.0);
            s.dot((9.0, 9.5));
            s.dot((15.0, 9.5));
        }
        I::Snowflake => {
            s.line((12.0, 21.0), (12.0, 3.0));
            s.line((4.21, 16.5), (19.79, 7.5));
            s.line((4.21, 7.5), (19.79, 16.5));
            s.path(&[(9.88, 4.38), (12.0, 6.5), (14.12, 4.38)]);
            s.path(&[(17.54, 6.35), (16.76, 9.25), (19.66, 10.03)]);
            s.path(&[(19.66, 13.97), (16.76, 14.75), (17.54, 17.65)]);
            s.path(&[(14.12, 19.62), (12.0, 17.5), (9.88, 19.62)]);
            s.path(&[(6.46, 17.65), (7.24, 14.75), (4.34, 13.97)]);
            s.path(&[(4.34, 10.03), (7.24, 9.25), (6.46, 6.35)]);
        }
        I::Tablet => {
            s.rounded((4.5, 3.0), (15.0, 18.0), 2.0);
            s.line((11.0, 17.5), (13.0, 17.5));
        }
        I::ThumbsDown => {
            s.rounded((3.0, 3.0), (4.0, 10.5), 1.5);
            s.path(&[(7.0, 13.0), (10.5, 20.5)]);
            s.arc((11.5, 18.5), 2.2, -15.0, 117.0);
            s.path(&[(13.63, 17.93), (13.0, 14.0), (19.0, 14.0)]);
            s.arc((19.0, 12.0), 2.0, -15.0, 90.0);
            s.path(&[(20.93, 11.48), (19.5, 4.5)]);
            s.arc((17.5, 5.0), 1.5, -90.0, 0.0);
            s.line((17.5, 3.5), (7.0, 3.5));
        }
        I::ThumbsUp => {
            s.rounded((3.0, 10.5), (4.0, 10.5), 1.5);
            s.path(&[(7.0, 11.0), (10.5, 3.5)]);
            s.arc((11.5, 5.5), 2.2, 243.0, 375.0);
            s.path(&[(13.63, 6.07), (13.0, 10.0), (19.0, 10.0)]);
            s.arc((19.0, 12.0), 2.0, 270.0, 375.0);
            s.path(&[(20.93, 12.52), (19.5, 19.5)]);
            s.arc((17.5, 19.0), 1.5, 0.0, 90.0);
            s.line((17.5, 20.5), (7.0, 20.5));
        }
        I::Timer => {
            s.circle((12.0, 13.5), 7.5);
            s.line((10.0, 3.0), (14.0, 3.0));
            s.line((12.0, 3.0), (12.0, 6.0));
            s.line((12.0, 13.5), (14.5, 11.0));
            s.line((18.1, 7.4), (19.5, 6.0));
        }
        I::Triangle => {
            s.polygon(&[(12.0, 3.5), (21.0, 19.5), (3.0, 19.5)]);
        }
        I::Truck => {
            s.line((4.5, 5.0), (14.0, 5.0));
            s.arc((4.5, 7.0), 2.0, 180.0, 270.0);
            s.line((2.5, 7.0), (2.5, 18.0));
            s.line((2.5, 18.0), (5.0, 18.0));
            s.line((9.0, 18.0), (15.0, 18.0));
            s.line((14.0, 5.0), (14.0, 18.0));
            s.path(&[
                (14.0, 9.0),
                (18.0, 9.0),
                (21.5, 13.0),
                (21.5, 18.0),
                (19.0, 18.0),
            ]);
            s.circle((7.0, 18.0), 2.0);
            s.circle((17.0, 18.0), 2.0);
        }
        I::Type => {
            s.path(&[(5.0, 7.0), (5.0, 4.5), (19.0, 4.5), (19.0, 7.0)]);
            s.line((12.0, 4.5), (12.0, 19.5));
            s.line((9.0, 19.5), (15.0, 19.5));
        }
        I::Umbrella => {
            s.arc((12.0, 12.0), 9.0, 180.0, 360.0);
            s.arc((6.0, 12.0), 3.0, 180.0, 360.0);
            s.arc((12.0, 12.0), 3.0, 180.0, 360.0);
            s.arc((18.0, 12.0), 3.0, 180.0, 360.0);
            s.line((12.0, 12.0), (12.0, 18.5));
            s.arc((10.0, 18.5), 2.0, 0.0, 180.0);
        }
        I::Underline => {
            s.line((7.0, 4.0), (7.0, 11.0));
            s.arc((12.0, 11.0), 5.0, 0.0, 180.0);
            s.line((17.0, 11.0), (17.0, 4.0));
            s.line((5.0, 20.0), (19.0, 20.0));
        }
        I::Unlink => {
            s.arc((9.0, 15.0), 3.0, -135.0, 45.0);
            s.arc((6.0, 18.0), 3.0, 45.0, 225.0);
            s.line((8.121, 20.121), (11.121, 17.121));
            s.line((3.879, 15.879), (6.879, 12.879));
            s.arc((18.0, 6.0), 3.0, -135.0, 45.0);
            s.arc((15.0, 9.0), 3.0, 45.0, 225.0);
            s.line((17.121, 11.121), (20.121, 8.121));
            s.line((12.879, 6.879), (15.879, 3.879));
            s.line((9.0, 3.0), (9.0, 5.5));
            s.line((3.0, 9.0), (5.5, 9.0));
            s.line((15.0, 21.0), (15.0, 18.5));
            s.line((21.0, 15.0), (18.5, 15.0));
        }
        I::Usb => {
            s.path(&[(8.0, 10.0), (8.0, 3.0), (16.0, 3.0), (16.0, 10.0)]);
            s.dot((10.5, 6.5));
            s.dot((13.5, 6.5));
            s.rounded((6.0, 10.0), (12.0, 8.0), 2.0);
            s.line((12.0, 18.0), (12.0, 21.5));
        }
        I::UserCheck => {
            s.circle((9.0, 8.0), 3.5);
            s.arc((9.0, 20.5), 6.5, 180.0, 360.0);
            s.path(&[(15.5, 10.0), (17.5, 12.0), (21.5, 8.0)]);
        }
        I::UserMinus => {
            s.circle((9.0, 8.0), 3.5);
            s.arc((9.0, 20.5), 6.5, 180.0, 360.0);
            s.line((16.0, 10.0), (22.0, 10.0));
        }
        I::UserPlus => {
            s.circle((9.0, 8.0), 3.5);
            s.arc((9.0, 20.5), 6.5, 180.0, 360.0);
            s.line((19.0, 7.0), (19.0, 13.0));
            s.line((16.0, 10.0), (22.0, 10.0));
        }

        I::Users => {
            s.circle((9.0, 8.5), 3.5);
            s.arc((9.0, 21.0), 6.5, 180.0, 360.0);
            s.arc((16.0, 7.5), 3.0, -75.0, 95.0);
            s.arc((16.0, 21.0), 5.5, 285.0, 360.0);
        }
        I::Video => {
            s.rounded((3.0, 6.0), (13.0, 12.0), 2.0);
            s.path(&[(16.0, 10.0), (21.0, 7.0), (21.0, 17.0), (16.0, 14.0)]);
        }
        I::Volume => {
            s.polygon(&[
                (4.0, 9.0),
                (8.0, 9.0),
                (13.0, 4.5),
                (13.0, 19.5),
                (8.0, 15.0),
                (4.0, 15.0),
            ]);
            s.arc((13.0, 12.0), 4.0, -50.0, 50.0);
        }
        I::VolumeHigh => {
            s.polygon(&[
                (4.0, 9.0),
                (8.0, 9.0),
                (13.0, 4.5),
                (13.0, 19.5),
                (8.0, 15.0),
                (4.0, 15.0),
            ]);
            s.arc((13.0, 12.0), 4.0, -50.0, 50.0);
            s.arc((13.0, 12.0), 8.0, -50.0, 50.0);
        }
        I::VolumeOff => {
            s.polygon(&[
                (4.0, 9.0),
                (8.0, 9.0),
                (13.0, 4.5),
                (13.0, 19.5),
                (8.0, 15.0),
                (4.0, 15.0),
            ]);
            s.line((16.0, 9.5), (21.0, 14.5));
            s.line((21.0, 9.5), (16.0, 14.5));
        }
        I::Wallet => {
            s.rounded((3.0, 5.0), (18.0, 15.0), 2.0);
            s.line((21.0, 9.5), (16.0, 9.5));
            s.arc((16.0, 12.0), 2.5, 90.0, 270.0);
            s.line((16.0, 14.5), (21.0, 14.5));
            s.dot((16.3, 12.0));
        }
        I::Wifi => {
            s.dot((12.0, 19.0));
            s.arc((12.0, 19.0), 4.5, 225.0, 315.0);
            s.arc((12.0, 19.0), 9.0, 225.0, 315.0);
            s.arc((12.0, 19.0), 13.5, 225.0, 315.0);
        }
        I::WifiOff => {
            s.dot((12.0, 19.0));
            s.arc((12.0, 19.0), 4.5, 225.0, 315.0);
            s.arc((12.0, 19.0), 9.0, 225.0, 315.0);
            s.arc((12.0, 19.0), 13.5, 225.0, 315.0);
            s.line((4.0, 4.0), (20.0, 20.0));
        }
        I::Wrench => {
            s.arc((16.0, 8.0), 5.0, 345.0, 471.4);
            s.arc((16.0, 8.0), 5.0, 158.6, 285.0);
            s.line((14.18, 12.66), (7.41, 19.41));
            s.line((11.34, 9.82), (4.59, 16.59));
            s.arc((6.0, 18.0), 2.0, 45.0, 225.0);
            s.path(&[(20.83, 6.71), (18.71, 8.83), (15.17, 5.29), (17.29, 3.17)]);
        }
        I::Zap => {
            s.polygon(&[
                (13.0, 2.5),
                (4.5, 13.5),
                (11.5, 13.5),
                (10.5, 21.5),
                (19.5, 10.5),
                (12.5, 10.5),
            ]);
        }
        I::ZoomIn => {
            s.circle((11.0, 11.0), 6.5);
            s.line((16.0, 16.0), (20.0, 20.0));
            s.line((11.0, 8.0), (11.0, 14.0));
            s.line((8.0, 11.0), (14.0, 11.0));
        }
        I::ZoomOut => {
            s.circle((11.0, 11.0), 6.5);
            s.line((16.0, 16.0), (20.0, 20.0));
            s.line((8.0, 11.0), (14.0, 11.0));
        }
    }
}

#[cfg(test)]
mod tests;
