//! Inline SVG icons (Phosphor Icons 2.1.1, MIT; DESIGN Overview: one vector set, never emoji).
//!
//! `icon(Icon::Check, None)` renders a decorative `<svg aria-hidden="true">` that inherits the
//! text color (`fill="currentColor"`); passing a label makes it a named image
//! (`role="img"` + `aria-label`) for the rare icon that carries meaning without visible text.
//! Icon-only buttons put their accessible name on the button, not on the icon. Path data lives in
//! `icons_data.rs` as compile-time constants, so no markup is assembled from runtime strings
//! (06 SEC-52). Sizes come from CSS classes (`icon`, `icon-sm`, `icon-lg`, ...), never from
//! inline styles (strict CSP).

use maud::{Markup, html};

use crate::icons_data::{BOLD, FILL, PATHS};

/// Every icon available to the four web crates (a Phosphor subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Icon {
    /// Phosphor `arrow-counter-clockwise`.
    ArrowCounterClockwise,
    /// Phosphor `arrow-down`.
    ArrowDown,
    /// Phosphor `arrow-left`.
    ArrowLeft,
    /// Phosphor `arrow-right`.
    ArrowRight,
    /// Phosphor `arrow-square-out`.
    ArrowSquareOut,
    /// Phosphor `arrow-up`.
    ArrowUp,
    /// Phosphor `arrows-clockwise`.
    ArrowsClockwise,
    /// Phosphor `arrows-in`.
    ArrowsIn,
    /// Phosphor `arrows-out`.
    ArrowsOut,
    /// Phosphor `backspace`.
    Backspace,
    /// Phosphor `bag`.
    Bag,
    /// Phosphor `bell`.
    Bell,
    /// Phosphor `bell-ringing`.
    BellRinging,
    /// Phosphor `bell-slash`.
    BellSlash,
    /// Phosphor `bowl-food`.
    BowlFood,
    /// Phosphor `calendar-blank`.
    CalendarBlank,
    /// Phosphor `camera`.
    Camera,
    /// Phosphor `caret-down`.
    CaretDown,
    /// Phosphor `caret-left`.
    CaretLeft,
    /// Phosphor `caret-right`.
    CaretRight,
    /// Phosphor `caret-up`.
    CaretUp,
    /// Phosphor `cash-register`.
    CashRegister,
    /// Phosphor `chair`.
    Chair,
    /// Phosphor `chart-bar`.
    ChartBar,
    /// Phosphor `check`.
    Check,
    /// Phosphor `check-circle`.
    CheckCircle,
    /// Phosphor `check-square`.
    CheckSquare,
    /// Phosphor `chef-hat`.
    ChefHat,
    /// Phosphor `clock`.
    Clock,
    /// Phosphor `coffee`.
    Coffee,
    /// Phosphor `cooking-pot`.
    CookingPot,
    /// Phosphor `copy`.
    Copy,
    /// Phosphor `device-mobile`.
    DeviceMobile,
    /// Phosphor `dots-three-vertical`.
    DotsThreeVertical,
    /// Phosphor `download-simple`.
    DownloadSimple,
    /// Phosphor `eye`.
    Eye,
    /// Phosphor `eye-slash`.
    EyeSlash,
    /// Phosphor `file-csv`.
    FileCsv,
    /// Phosphor `flask`.
    Flask,
    /// Phosphor `fork-knife`.
    ForkKnife,
    /// Phosphor `funnel`.
    Funnel,
    /// Phosphor `gear`.
    Gear,
    /// Phosphor `hamburger`.
    Hamburger,
    /// Phosphor `hand-coins`.
    HandCoins,
    /// Phosphor `hand-tap`.
    HandTap,
    /// Phosphor `hourglass-medium`.
    HourglassMedium,
    /// Phosphor `house`.
    House,
    /// Phosphor `image`.
    Image,
    /// Phosphor `info`.
    Info,
    /// Phosphor `keyboard`.
    Keyboard,
    /// Phosphor `list`.
    List,
    /// Phosphor `list-plus`.
    ListPlus,
    /// Phosphor `lock`.
    Lock,
    /// Phosphor `lock-key`.
    LockKey,
    /// Phosphor `lock-open`.
    LockOpen,
    /// Phosphor `magnifying-glass`.
    MagnifyingGlass,
    /// Phosphor `minus`.
    Minus,
    /// Phosphor `money`.
    Money,
    /// Phosphor `moon`.
    Moon,
    /// Phosphor `note-pencil`.
    NotePencil,
    /// Phosphor `pencil-simple`.
    PencilSimple,
    /// Phosphor `percent`.
    Percent,
    /// Phosphor `play`.
    Play,
    /// Phosphor `plus`.
    Plus,
    /// Phosphor `printer`.
    Printer,
    /// Phosphor `prohibit`.
    Prohibit,
    /// Phosphor `qr-code`.
    QrCode,
    /// Phosphor `question`.
    Question,
    /// Phosphor `receipt`.
    Receipt,
    /// Phosphor `scan`.
    Scan,
    /// Phosphor `share-network`.
    ShareNetwork,
    /// Phosphor `shield-check`.
    ShieldCheck,
    /// Phosphor `shopping-cart-simple`.
    ShoppingCartSimple,
    /// Phosphor `sign-in`.
    SignIn,
    /// Phosphor `sign-out`.
    SignOut,
    /// Phosphor `sliders-horizontal`.
    SlidersHorizontal,
    /// Phosphor `speaker-high`.
    SpeakerHigh,
    /// Phosphor `speaker-slash`.
    SpeakerSlash,
    /// Phosphor `square`.
    Square,
    /// Phosphor `squares-four`.
    SquaresFour,
    /// Phosphor `storefront`.
    Storefront,
    /// Phosphor `sun`.
    Sun,
    /// Phosphor `table`.
    Table,
    /// Phosphor `tag`.
    Tag,
    /// Phosphor `television-simple`.
    TelevisionSimple,
    /// Phosphor `ticket`.
    Ticket,
    /// Phosphor `timer`.
    Timer,
    /// Phosphor `trash`.
    Trash,
    /// Phosphor `upload-simple`.
    UploadSimple,
    /// Phosphor `user`.
    User,
    /// Phosphor `user-circle`.
    UserCircle,
    /// Phosphor `users`.
    Users,
    /// Phosphor `vibrate`.
    Vibrate,
    /// Phosphor `wallet`.
    Wallet,
    /// Phosphor `warning`.
    Warning,
    /// Phosphor `warning-circle`.
    WarningCircle,
    /// Phosphor `warning-octagon`.
    WarningOctagon,
    /// Phosphor `wifi-high`.
    WifiHigh,
    /// Phosphor `wifi-slash`.
    WifiSlash,
    /// Phosphor `x`.
    X,
    /// Phosphor `x-circle`.
    XCircle,
}

/// Phosphor weight. Regular (about 1.5 px at 24 px) is the default; Fill marks a selected or
/// emphasized state (for example the current navigation item); Bold keeps small glyphs legible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum IconWeight {
    /// Outline weight (default).
    #[default]
    Regular,
    /// Solid weight.
    Fill,
    /// Heavier outline.
    Bold,
}

/// Rendered size of an icon (CSS class; the SVG keeps a 24 px intrinsic size).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum IconSize {
    /// 16 px (chips, inline captions).
    Xs,
    /// 20 px (buttons).
    Sm,
    /// 24 px (default).
    #[default]
    Md,
    /// 32 px (empty and error states).
    Lg,
    /// 48 px (hero states).
    Xl,
}

impl IconSize {
    fn class(self) -> &'static str {
        match self {
            Self::Xs => "icon icon-xs",
            Self::Sm => "icon icon-sm",
            Self::Md => "icon",
            Self::Lg => "icon icon-lg",
            Self::Xl => "icon icon-xl",
        }
    }
}

impl Icon {
    /// Every icon, in name order.
    pub const ALL: &'static [Icon] = &[
        Self::ArrowCounterClockwise,
        Self::ArrowDown,
        Self::ArrowLeft,
        Self::ArrowRight,
        Self::ArrowSquareOut,
        Self::ArrowUp,
        Self::ArrowsClockwise,
        Self::ArrowsIn,
        Self::ArrowsOut,
        Self::Backspace,
        Self::Bag,
        Self::Bell,
        Self::BellRinging,
        Self::BellSlash,
        Self::BowlFood,
        Self::CalendarBlank,
        Self::Camera,
        Self::CaretDown,
        Self::CaretLeft,
        Self::CaretRight,
        Self::CaretUp,
        Self::CashRegister,
        Self::Chair,
        Self::ChartBar,
        Self::Check,
        Self::CheckCircle,
        Self::CheckSquare,
        Self::ChefHat,
        Self::Clock,
        Self::Coffee,
        Self::CookingPot,
        Self::Copy,
        Self::DeviceMobile,
        Self::DotsThreeVertical,
        Self::DownloadSimple,
        Self::Eye,
        Self::EyeSlash,
        Self::FileCsv,
        Self::Flask,
        Self::ForkKnife,
        Self::Funnel,
        Self::Gear,
        Self::Hamburger,
        Self::HandCoins,
        Self::HandTap,
        Self::HourglassMedium,
        Self::House,
        Self::Image,
        Self::Info,
        Self::Keyboard,
        Self::List,
        Self::ListPlus,
        Self::Lock,
        Self::LockKey,
        Self::LockOpen,
        Self::MagnifyingGlass,
        Self::Minus,
        Self::Money,
        Self::Moon,
        Self::NotePencil,
        Self::PencilSimple,
        Self::Percent,
        Self::Play,
        Self::Plus,
        Self::Printer,
        Self::Prohibit,
        Self::QrCode,
        Self::Question,
        Self::Receipt,
        Self::Scan,
        Self::ShareNetwork,
        Self::ShieldCheck,
        Self::ShoppingCartSimple,
        Self::SignIn,
        Self::SignOut,
        Self::SlidersHorizontal,
        Self::SpeakerHigh,
        Self::SpeakerSlash,
        Self::Square,
        Self::SquaresFour,
        Self::Storefront,
        Self::Sun,
        Self::Table,
        Self::Tag,
        Self::TelevisionSimple,
        Self::Ticket,
        Self::Timer,
        Self::Trash,
        Self::UploadSimple,
        Self::User,
        Self::UserCircle,
        Self::Users,
        Self::Vibrate,
        Self::Wallet,
        Self::Warning,
        Self::WarningCircle,
        Self::WarningOctagon,
        Self::WifiHigh,
        Self::WifiSlash,
        Self::X,
        Self::XCircle,
    ];

    /// The Phosphor kebab-case name, for example `"qr-code"`.
    pub fn name(self) -> &'static str {
        match self {
            Self::ArrowCounterClockwise => "arrow-counter-clockwise",
            Self::ArrowDown => "arrow-down",
            Self::ArrowLeft => "arrow-left",
            Self::ArrowRight => "arrow-right",
            Self::ArrowSquareOut => "arrow-square-out",
            Self::ArrowUp => "arrow-up",
            Self::ArrowsClockwise => "arrows-clockwise",
            Self::ArrowsIn => "arrows-in",
            Self::ArrowsOut => "arrows-out",
            Self::Backspace => "backspace",
            Self::Bag => "bag",
            Self::Bell => "bell",
            Self::BellRinging => "bell-ringing",
            Self::BellSlash => "bell-slash",
            Self::BowlFood => "bowl-food",
            Self::CalendarBlank => "calendar-blank",
            Self::Camera => "camera",
            Self::CaretDown => "caret-down",
            Self::CaretLeft => "caret-left",
            Self::CaretRight => "caret-right",
            Self::CaretUp => "caret-up",
            Self::CashRegister => "cash-register",
            Self::Chair => "chair",
            Self::ChartBar => "chart-bar",
            Self::Check => "check",
            Self::CheckCircle => "check-circle",
            Self::CheckSquare => "check-square",
            Self::ChefHat => "chef-hat",
            Self::Clock => "clock",
            Self::Coffee => "coffee",
            Self::CookingPot => "cooking-pot",
            Self::Copy => "copy",
            Self::DeviceMobile => "device-mobile",
            Self::DotsThreeVertical => "dots-three-vertical",
            Self::DownloadSimple => "download-simple",
            Self::Eye => "eye",
            Self::EyeSlash => "eye-slash",
            Self::FileCsv => "file-csv",
            Self::Flask => "flask",
            Self::ForkKnife => "fork-knife",
            Self::Funnel => "funnel",
            Self::Gear => "gear",
            Self::Hamburger => "hamburger",
            Self::HandCoins => "hand-coins",
            Self::HandTap => "hand-tap",
            Self::HourglassMedium => "hourglass-medium",
            Self::House => "house",
            Self::Image => "image",
            Self::Info => "info",
            Self::Keyboard => "keyboard",
            Self::List => "list",
            Self::ListPlus => "list-plus",
            Self::Lock => "lock",
            Self::LockKey => "lock-key",
            Self::LockOpen => "lock-open",
            Self::MagnifyingGlass => "magnifying-glass",
            Self::Minus => "minus",
            Self::Money => "money",
            Self::Moon => "moon",
            Self::NotePencil => "note-pencil",
            Self::PencilSimple => "pencil-simple",
            Self::Percent => "percent",
            Self::Play => "play",
            Self::Plus => "plus",
            Self::Printer => "printer",
            Self::Prohibit => "prohibit",
            Self::QrCode => "qr-code",
            Self::Question => "question",
            Self::Receipt => "receipt",
            Self::Scan => "scan",
            Self::ShareNetwork => "share-network",
            Self::ShieldCheck => "shield-check",
            Self::ShoppingCartSimple => "shopping-cart-simple",
            Self::SignIn => "sign-in",
            Self::SignOut => "sign-out",
            Self::SlidersHorizontal => "sliders-horizontal",
            Self::SpeakerHigh => "speaker-high",
            Self::SpeakerSlash => "speaker-slash",
            Self::Square => "square",
            Self::SquaresFour => "squares-four",
            Self::Storefront => "storefront",
            Self::Sun => "sun",
            Self::Table => "table",
            Self::Tag => "tag",
            Self::TelevisionSimple => "television-simple",
            Self::Ticket => "ticket",
            Self::Timer => "timer",
            Self::Trash => "trash",
            Self::UploadSimple => "upload-simple",
            Self::User => "user",
            Self::UserCircle => "user-circle",
            Self::Users => "users",
            Self::Vibrate => "vibrate",
            Self::Wallet => "wallet",
            Self::Warning => "warning",
            Self::WarningCircle => "warning-circle",
            Self::WarningOctagon => "warning-octagon",
            Self::WifiHigh => "wifi-high",
            Self::WifiSlash => "wifi-slash",
            Self::X => "x",
            Self::XCircle => "x-circle",
        }
    }

    /// The SVG path data for a weight (`None` only if the data table were incomplete, which the
    /// tests rule out).
    pub fn path(self, weight: IconWeight) -> Option<&'static str> {
        let table = match weight {
            IconWeight::Regular => PATHS,
            IconWeight::Fill => FILL,
            IconWeight::Bold => BOLD,
        };
        let name = self.name();
        table
            .binary_search_by(|(n, _)| (*n).cmp(name))
            .ok()
            .and_then(|i| table.get(i))
            .map(|(_, d)| *d)
    }
}

/// A regular-weight, 24 px icon. `label: None` (the usual case, next to visible text) renders it
/// decorative (`aria-hidden="true"`); `Some(label)` renders a named image.
pub fn icon(icon: Icon, label: Option<&str>) -> Markup {
    icon_with(icon, IconWeight::Regular, IconSize::Md, label)
}

/// An icon with an explicit weight and size (see [`icon`]).
pub fn icon_with(icon: Icon, weight: IconWeight, size: IconSize, label: Option<&str>) -> Markup {
    let d = icon.path(weight).unwrap_or_default();
    match label {
        None => html! {
            svg class=(size.class()) viewBox="0 0 256 256" width="24" height="24" fill="currentColor"
                aria-hidden="true" focusable="false" data-icon=(icon.name()) {
                path d=(d) {}
            }
        },
        Some(text) => html! {
            svg class=(size.class()) viewBox="0 0 256 256" width="24" height="24" fill="currentColor"
                role="img" aria-label=(text) focusable="false" data-icon=(icon.name()) {
                title { (text) }
                path d=(d) {}
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_has_all_three_weights_and_sorted_tables() {
        for table in [PATHS, FILL, BOLD] {
            assert!(
                table.windows(2).all(|w| w[0].0 < w[1].0),
                "sorted for binary search"
            );
            assert_eq!(table.len(), Icon::ALL.len());
        }
        for i in Icon::ALL {
            for w in [IconWeight::Regular, IconWeight::Fill, IconWeight::Bold] {
                let d = i.path(w).unwrap_or_else(|| panic!("{} {w:?}", i.name()));
                assert!(d.starts_with('M'), "{}", i.name());
            }
        }
        assert!(Icon::ALL.windows(2).all(|w| w[0].name() < w[1].name()));
    }

    #[test]
    fn decorative_and_labelled_icons() {
        let deco = icon(Icon::Check, None).into_string();
        assert!(deco.contains(r#"aria-hidden="true""#));
        assert!(deco.contains(r#"viewBox="0 0 256 256""#));
        assert!(!deco.contains("role="));
        assert!(!deco.contains(crate::STYLE_ATTR));
        let named = icon(Icon::WifiSlash, Some("Terputus")).into_string();
        assert!(named.contains(r#"role="img""#) && named.contains(r#"aria-label="Terputus""#));
        assert!(named.contains("<title>Terputus</title>"));
        assert!(!named.contains("aria-hidden"));
        let big = icon_with(Icon::Bell, IconWeight::Fill, IconSize::Lg, None).into_string();
        assert!(big.contains(r#"class="icon icon-lg""#));
        assert_ne!(
            Icon::Bell.path(IconWeight::Fill),
            Icon::Bell.path(IconWeight::Regular)
        );
    }
}
