//! Safe Direct2D/DirectWrite drawing wrapper with hardware-first / software-fallback rendering,
//! bounded bitmap & text-layout caches, and reusable UTF-16 scratch buffers.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use velt_core::IconPixels;
use velt_core::i18n::ResolvedLang;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT,
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE, D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_CAP_STYLE_ROUND,
    D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE, D2D1_DASH_STYLE_CUSTOM,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS, D2D1_LINE_JOIN_ROUND,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_PRESENT_OPTIONS_IMMEDIATELY,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_HARDWARE, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE, D2D1_TEXT_ANTIALIAS_MODE,
    D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory,
    ID2D1Bitmap, ID2D1Factory, ID2D1GeometrySink, ID2D1HwndRenderTarget, ID2D1Layer,
    ID2D1PathGeometry, ID2D1RenderTarget, ID2D1SolidColorBrush, ID2D1StrokeStyle,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_MEDIUM,
    DWRITE_FONT_WEIGHT_REGULAR, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_HIT_TEST_METRICS,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP, DWriteCreateFactory, IDWriteFactory,
    IDWriteTextFormat, IDWriteTextLayout, IDWriteTextLayout1,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows_core::{BOOL, Interface, PCWSTR, w};
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderPreference {
    Auto,
    Hardware,
    Software,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderBackend {
    Hardware,
    Software,
}

impl RenderBackend {
    pub fn label(self) -> &'static str {
        let s = &velt_core::i18n::strings().ui_theme;
        match self {
            Self::Hardware => s.render_hardware,
            Self::Software => s.render_software,
        }
    }
}

#[derive(Clone, Copy)]
pub struct ChartColors {
    pub stroke: D2D1_COLOR_F,
    pub fill: D2D1_COLOR_F,
    pub grid: D2D1_COLOR_F,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SidebarIcon {
    Processes,
    Performance,
    Startup,
    Users,
    Services,
    Hunter,
    MemoryCleaner,
    Settings,
    Kernel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UiGlyph {
    Eye,
    Warning,
    Leaf,
    ShieldCheck,
    Stop,
    Play,
    Restart,
    Folder,
    Pause,
    Copy,
    ZoomIn,
    ZoomOut,
    Scissors,
    Activity,
    Taskbar,
    Keyboard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontStyle {
    Body,
    BodyMedium,
    Small,
    SmallMono,
    SmallMonoWrap,
    KpiValue,
    Brand,
    Mono,
    Headline,
    HeroFigure,
    SubFigure,
    PaperBrand,
    PaperEdition,
    PaperCaption,
    PaperValue,
    PaperStrong,
    PaperReading,
    PaperReadingStrong,
    // Fluent / WinUI 3 type scale (14/12 body sizes, 28 page title, 20 section).
    FluentTitle,
    FluentSection,
    FluentBase,
    FluentBaseMed,
    FluentBaseSemi,
    FluentSmall,
    FluentSmallMed,
    // Neutral type scale (24 page title, 13px compact controls).
    NeutralTitle,
    NeutralSm,
    NeutralSmMed,
    NeutralSmSemi,
}

// Width caches are indexed by the discriminant, including styles belonging
// to another edition when a Plus window changes style.
const FONT_STYLE_COUNT: usize = FontStyle::NeutralSmSemi as usize + 1;

#[derive(Debug, Clone, Copy, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    pub fn intersect(self, other: Self) -> Option<Self> {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = (self.x + self.w).min(other.x + other.w);
        let y1 = (self.y + self.h).min(other.y + other.h);
        if x1 > x0 && y1 > y0 {
            Some(Self::new(x0, y0, x1 - x0, y1 - y0))
        } else {
            None
        }
    }

    fn to_d2d(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x.round(),
            top: self.y.round(),
            right: (self.x + self.w).round(),
            bottom: (self.y + self.h).round(),
        }
    }
}

struct ChartGeometry {
    key: (u64, [u32; 5]),
    area: ID2D1PathGeometry,
    line: ID2D1PathGeometry,
}

const TEXT_LAYOUT_CAPACITY: usize = 2048;

#[derive(Clone, PartialEq, Eq, Hash)]
struct TextLayoutKey {
    text: String,
    style: FontStyle,
    width: u32,
    height: u32,
    align: TextAlign,
    font_scale_pct: u8,
}

const LRU_NONE: usize = usize::MAX;

struct TextLayoutNode {
    key: TextLayoutKey,
    layout: IDWriteTextLayout,
    prev: usize,
    next: usize,
}

struct TextLayoutCache {
    index: HashMap<TextLayoutKey, usize>,
    nodes: Vec<TextLayoutNode>,
    head: usize,
    tail: usize,
    lookup: TextLayoutKey,
}

impl TextLayoutCache {
    fn new() -> Self {
        Self {
            index: HashMap::with_capacity(TEXT_LAYOUT_CAPACITY),
            nodes: Vec::with_capacity(TEXT_LAYOUT_CAPACITY),
            head: LRU_NONE,
            tail: LRU_NONE,
            lookup: TextLayoutKey {
                text: String::with_capacity(512),
                style: FontStyle::Body,
                width: 0,
                height: 0,
                align: TextAlign::Left,
                font_scale_pct: 100,
            },
        }
    }

    fn clear(&mut self) {
        self.index.clear();
        self.nodes.clear();
        self.head = LRU_NONE;
        self.tail = LRU_NONE;
        self.lookup.text.clear();
    }

    fn clear_and_shrink(&mut self) {
        self.clear();
        self.index.shrink_to_fit();
        self.nodes.shrink_to_fit();
        self.lookup.text.shrink_to(512);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.nodes.len()
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    #[cfg(test)]
    fn contains_key(&self, key: &TextLayoutKey) -> bool {
        self.index.contains_key(key)
    }

    fn touch(&mut self, idx: usize) {
        if idx == self.tail || self.nodes.len() <= 1 {
            return;
        }
        let prev = self.nodes[idx].prev;
        let next = self.nodes[idx].next;
        if prev != LRU_NONE {
            self.nodes[prev].next = next;
        } else {
            self.head = next;
        }
        if next != LRU_NONE {
            self.nodes[next].prev = prev;
        }
        self.nodes[idx].prev = self.tail;
        self.nodes[idx].next = LRU_NONE;
        if self.tail != LRU_NONE {
            self.nodes[self.tail].next = idx;
        }
        self.tail = idx;
        if self.head == LRU_NONE {
            self.head = idx;
        }
    }

    fn get_and_touch(&mut self) -> Option<IDWriteTextLayout> {
        let idx = *self.index.get(&self.lookup)?;
        self.touch(idx);
        Some(self.nodes[idx].layout.clone())
    }

    fn insert(&mut self, layout: IDWriteTextLayout) {
        let key = self.lookup.clone();
        if self.nodes.len() < TEXT_LAYOUT_CAPACITY {
            let idx = self.nodes.len();
            let prev = self.tail;
            self.nodes.push(TextLayoutNode {
                key: key.clone(),
                layout,
                prev,
                next: LRU_NONE,
            });
            if prev != LRU_NONE {
                self.nodes[prev].next = idx;
            } else {
                self.head = idx;
            }
            self.tail = idx;
            self.index.insert(key, idx);
        } else if self.head != LRU_NONE {
            let idx = self.head;
            self.index.remove(&self.nodes[idx].key);
            self.nodes[idx].key = key.clone();
            self.nodes[idx].layout = layout;
            self.index.insert(key, idx);
            self.touch(idx);
        }
    }
}

const VECTOR_ICON_CAPACITY: usize = 128;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum VectorIcon {
    Sidebar(SidebarIcon),
    Glyph(UiGlyph),
    Placeholder,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct VectorIconKey {
    icon: VectorIcon,
    rect: [u32; 4],
    colors: [[u32; 4]; 3],
    dpi: u32,
}

struct IconBitmap {
    bitmap: ID2D1Bitmap,
    bounds: Rect,
}

#[must_use = "ClipGuard pops the clip when dropped"]
pub struct ClipGuard {
    target: Option<ID2D1RenderTarget>,
    clip_depth: Rc<Cell<u32>>,
}

impl Drop for ClipGuard {
    fn drop(&mut self) {
        if let Some(target) = &self.target {
            let depth = self.clip_depth.get();
            debug_assert!(depth > 0, "D2D clip stack underflow");
            self.clip_depth.set(depth.saturating_sub(1));
            // SAFETY: Paired with push_clip() on the active render target.
            unsafe {
                target.PopAxisAlignedClip();
            }
        }
    }
}

#[must_use = "OpacityGuard composites the layer when dropped"]
pub(crate) struct OpacityGuard {
    target: ID2D1RenderTarget,
    depth: Rc<Cell<u32>>,
    text_aa: D2D1_TEXT_ANTIALIAS_MODE,
}

impl Drop for OpacityGuard {
    fn drop(&mut self) {
        let depth = self.depth.get();
        debug_assert_eq!(depth, 1, "unbalanced D2D opacity layer");
        self.depth.set(depth.saturating_sub(1));
        // SAFETY: Paired with push_opacity() on the active render target.
        unsafe {
            self.target.PopLayer();
            self.target.SetTextAntialiasMode(self.text_aa);
        }
    }
}

#[must_use = "TranslationGuard restores the drawing origin when dropped"]
pub(crate) struct TranslationGuard {
    target: ID2D1RenderTarget,
    original: Matrix3x2,
}

impl Drop for TranslationGuard {
    fn drop(&mut self) {
        // SAFETY: Restores the active target's transform saved by translate_y().
        unsafe { self.target.SetTransform(&self.original) };
    }
}

struct VectorCanvas<'a> {
    factory: &'a ID2D1Factory,
    target: &'a ID2D1RenderTarget,
    brush: &'a ID2D1SolidColorBrush,
    round_style: Option<&'a ID2D1StrokeStyle>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DrawRetry {
    Ready,
    Pending,
    Spent,
}

pub struct Painter {
    charts: RefCell<Vec<Option<ChartGeometry>>>,
    pixel_size: (u32, u32),
    factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    target: Option<ID2D1HwndRenderTarget>,
    #[cfg(test)]
    offscreen_target: Option<ID2D1RenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    dashed_style: Option<ID2D1StrokeStyle>,
    round_style: Option<ID2D1StrokeStyle>,
    bitmap_cache: HashMap<String, Option<ID2D1Bitmap>>,
    bitmap_order: VecDeque<String>,
    text_width_cache: RefCell<[HashMap<String, f32>; FONT_STYLE_COUNT]>,
    text_width_order: RefCell<[VecDeque<String>; FONT_STYLE_COUNT]>,
    text_layout_cache: RefCell<TextLayoutCache>,
    vector_icons: RefCell<HashMap<VectorIconKey, IconBitmap>>,
    vector_icon_order: RefCell<VecDeque<VectorIconKey>>,
    utf16_buf: RefCell<Vec<u16>>,
    bgra_buf: RefCell<Vec<u8>>,
    aa_mode: Cell<Option<D2D1_ANTIALIAS_MODE>>,
    clip_depth: Rc<Cell<u32>>,
    opacity_depth: Rc<Cell<u32>>,
    measure_only: Cell<bool>,
    draw_retry: Cell<DrawRetry>,
    opacity_layer: RefCell<Option<ID2D1Layer>>,
    backend: RenderBackend,
    render_pref: RenderPreference,
    dpi: u32,
    font_scale_pct: u8,
    lang: ResolvedLang,
    fmt_body: IDWriteTextFormat,
    fmt_body_med: IDWriteTextFormat,
    fmt_small: IDWriteTextFormat,
    fmt_small_mono: IDWriteTextFormat,
    fmt_small_mono_wrap: IDWriteTextFormat,
    fmt_kpi: IDWriteTextFormat,
    fmt_brand: IDWriteTextFormat,
    fmt_mono: IDWriteTextFormat,
    fmt_headline: IDWriteTextFormat,
    fmt_hero_figure: IDWriteTextFormat,
    fmt_sub_figure: IDWriteTextFormat,
    fmt_paper_brand: IDWriteTextFormat,
    fmt_paper_edition: IDWriteTextFormat,
    fmt_paper_caption: IDWriteTextFormat,
    fmt_paper_value: IDWriteTextFormat,
    fmt_paper_strong: IDWriteTextFormat,
    fmt_paper_reading: IDWriteTextFormat,
    fmt_paper_reading_strong: IDWriteTextFormat,
    fmt_fluent_title: IDWriteTextFormat,
    fmt_fluent_section: IDWriteTextFormat,
    fmt_fluent_base: IDWriteTextFormat,
    fmt_fluent_base_med: IDWriteTextFormat,
    fmt_fluent_base_semi: IDWriteTextFormat,
    fmt_fluent_small: IDWriteTextFormat,
    fmt_fluent_small_med: IDWriteTextFormat,
    fmt_neutral_title: IDWriteTextFormat,
    fmt_neutral_sm: IDWriteTextFormat,
    fmt_neutral_sm_med: IDWriteTextFormat,
    fmt_neutral_sm_semi: IDWriteTextFormat,
}

struct TextFormats {
    body: IDWriteTextFormat,
    body_med: IDWriteTextFormat,
    small: IDWriteTextFormat,
    small_mono: IDWriteTextFormat,
    small_mono_wrap: IDWriteTextFormat,
    kpi: IDWriteTextFormat,
    brand: IDWriteTextFormat,
    mono: IDWriteTextFormat,
    headline: IDWriteTextFormat,
    hero_figure: IDWriteTextFormat,
    sub_figure: IDWriteTextFormat,
    paper_brand: IDWriteTextFormat,
    paper_edition: IDWriteTextFormat,
    paper_caption: IDWriteTextFormat,
    paper_value: IDWriteTextFormat,
    paper_strong: IDWriteTextFormat,
    paper_reading: IDWriteTextFormat,
    paper_reading_strong: IDWriteTextFormat,
    fluent_title: IDWriteTextFormat,
    fluent_section: IDWriteTextFormat,
    fluent_base: IDWriteTextFormat,
    fluent_base_med: IDWriteTextFormat,
    fluent_base_semi: IDWriteTextFormat,
    fluent_small: IDWriteTextFormat,
    fluent_small_med: IDWriteTextFormat,
    neutral_title: IDWriteTextFormat,
    neutral_sm: IDWriteTextFormat,
    neutral_sm_med: IDWriteTextFormat,
    neutral_sm_semi: IDWriteTextFormat,
}

fn encode_wide_stack(s: &str, buf: &mut [u16; 64]) -> PCWSTR {
    let mut len = 0usize;
    for unit in s.encode_utf16() {
        if len + 1 >= buf.len() {
            break;
        }
        buf[len] = unit;
        len += 1;
    }
    buf[len] = 0;
    PCWSTR(buf.as_ptr())
}

fn make_format(
    dwrite: &IDWriteFactory,
    family: PCWSTR,
    locale: PCWSTR,
    weight: DWRITE_FONT_WEIGHT,
    size: f32,
    wrap: bool,
) -> windows_core::Result<IDWriteTextFormat> {
    // SAFETY: DirectWrite factory creates an immutable-layout text format; `family` and `locale`
    // point to valid NUL-terminated UTF-16 buffers for the duration of this call.
    unsafe {
        let fmt = dwrite.CreateTextFormat(
            family,
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            locale,
        )?;
        if wrap {
            fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        } else {
            fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        }
        let trimming_sign = dwrite.CreateEllipsisTrimmingSign(&fmt)?;
        let trimming = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        fmt.SetTrimming(&trimming, Some(&trimming_sign))?;
        Ok(fmt)
    }
}

/// Bounds shared by the ridge, its ruler, the secondary series and pointer readouts.
pub(crate) fn horizon_plot(rect: Rect) -> Rect {
    let big = rect.h > 60.0;
    let right_inset = (if big { 32.0_f32 } else { 20.0_f32 }).min(rect.w * 0.15);
    let curve_w = (rect.w - right_inset).max(2.0);
    let pad_top = if big {
        (rect.h * 0.35).min(28.0)
    } else {
        (rect.h * 0.20).min(8.0)
    };
    let pad_bot = if big {
        if rect.h >= 140.0 {
            26.0
        } else {
            (rect.h * 0.14).min(12.0)
        }
    } else {
        (rect.h * 0.16).min(6.0)
    };
    let usable_h = (rect.h - pad_top - pad_bot).max(1.0);
    Rect::new(rect.x, rect.y + pad_top, curve_w, usable_h)
}

// Resolve the Paper wordmark's two native families once per format rebuild.
// A missing family passed straight to DirectWrite can select a different default.
fn paper_wordmark_font(dwrite: &IDWriteFactory) -> PCWSTR {
    let preferred = w!("Segoe UI Variable Text");
    let mut collection = None;
    let mut index = 0;
    let mut found = BOOL(0);
    // SAFETY: the factory is live; the family is static and all outputs are local.
    unsafe {
        if dwrite
            .GetSystemFontCollection(&mut collection, false)
            .is_ok()
            && let Some(fonts) = collection
            && fonts
                .FindFamilyName(preferred, &mut index, &mut found)
                .is_ok()
            && found.as_bool()
        {
            return preferred;
        }
    }
    w!("Segoe UI")
}

fn build_formats(
    dwrite: &IDWriteFactory,
    lang: ResolvedLang,
    scale_pct: u8,
) -> windows_core::Result<TextFormats> {
    let meta = lang.meta();
    let mut ui_font_buf = [0u16; 64];
    let mut locale_buf = [0u16; 64];
    let ui_font = encode_wide_stack(meta.ui_font, &mut ui_font_buf);
    let locale = encode_wide_stack(meta.dwrite_locale, &mut locale_buf);
    let mono_font = w!("Cascadia Mono");
    let s = (scale_pct as f32) / 100.0;
    let wordmark = paper_wordmark_font(dwrite);
    Ok(TextFormats {
        body: make_format(
            dwrite,
            ui_font,
            locale,
            DWRITE_FONT_WEIGHT_REGULAR,
            13.0 * s,
            false,
        )?,
        body_med: make_format(
            dwrite,
            ui_font,
            locale,
            DWRITE_FONT_WEIGHT_MEDIUM,
            13.0 * s,
            false,
        )?,
        small: make_format(
            dwrite,
            ui_font,
            locale,
            DWRITE_FONT_WEIGHT_REGULAR,
            11.0 * s,
            false,
        )?,
        small_mono: make_format(
            dwrite,
            mono_font,
            locale,
            DWRITE_FONT_WEIGHT_REGULAR,
            11.0 * s,
            false,
        )?,
        small_mono_wrap: make_format(
            dwrite,
            mono_font,
            locale,
            DWRITE_FONT_WEIGHT_REGULAR,
            11.0 * s,
            true,
        )?,
        kpi: make_format(
            dwrite,
            ui_font,
            locale,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            19.0 * s,
            false,
        )?,
        brand: make_format(
            dwrite,
            ui_font,
            locale,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            14.0 * s,
            false,
        )?,
        mono: make_format(
            dwrite,
            mono_font,
            locale,
            DWRITE_FONT_WEIGHT_REGULAR,
            12.0 * s,
            false,
        )?,
        headline: make_format(
            dwrite,
            ui_font,
            locale,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            22.0 * s,
            false,
        )?,
        hero_figure: make_format(
            dwrite,
            ui_font,
            locale,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            27.0 * s,
            false,
        )?,
        sub_figure: make_format(
            dwrite,
            ui_font,
            locale,
            DWRITE_FONT_WEIGHT_MEDIUM,
            17.5 * s,
            false,
        )?,
        paper_brand: make_format(
            dwrite,
            wordmark,
            locale,
            DWRITE_FONT_WEIGHT_BOLD,
            17.0 * s,
            false,
        )?,
        paper_edition: make_format(
            dwrite,
            wordmark,
            locale,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            10.4 * s,
            false,
        )?,
        paper_caption: make_format(
            dwrite,
            w!("Segoe UI"),
            locale,
            DWRITE_FONT_WEIGHT_REGULAR,
            12.0 * s,
            false,
        )?,
        paper_value: make_format(
            dwrite,
            w!("Segoe UI"),
            locale,
            DWRITE_FONT_WEIGHT_REGULAR,
            13.0 * s,
            false,
        )?,
        paper_strong: make_format(
            dwrite,
            w!("Segoe UI"),
            locale,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            13.0 * s,
            false,
        )?,
        paper_reading_strong: make_format(
            dwrite,
            w!("Segoe UI"),
            locale,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            22.0 * s,
            false,
        )?,
        paper_reading: make_format(
            dwrite,
            w!("Segoe UI"),
            locale,
            DWRITE_FONT_WEIGHT_MEDIUM,
            22.0 * s,
            false,
        )?,
        fluent_title: make_format(
            dwrite,
            ui_font,
            locale,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            28.0 * s,
            false,
        )?,
        fluent_section: make_format(
            dwrite,
            ui_font,
            locale,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            20.0 * s,
            false,
        )?,
        fluent_base: make_format(
            dwrite,
            ui_font,
            locale,
            DWRITE_FONT_WEIGHT_REGULAR,
            14.0 * s,
            false,
        )?,
        fluent_base_med: make_format(
            dwrite,
            ui_font,
            locale,
            DWRITE_FONT_WEIGHT_MEDIUM,
            14.0 * s,
            false,
        )?,
        fluent_base_semi: make_format(
            dwrite,
            ui_font,
            locale,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            14.0 * s,
            false,
        )?,
        fluent_small: make_format(
            dwrite,
            ui_font,
            locale,
            DWRITE_FONT_WEIGHT_REGULAR,
            12.0 * s,
            false,
        )?,
        fluent_small_med: make_format(
            dwrite,
            ui_font,
            locale,
            DWRITE_FONT_WEIGHT_MEDIUM,
            12.0 * s,
            false,
        )?,
        neutral_title: make_format(
            dwrite,
            ui_font,
            locale,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            24.0 * s,
            false,
        )?,
        neutral_sm: make_format(
            dwrite,
            ui_font,
            locale,
            DWRITE_FONT_WEIGHT_REGULAR,
            13.0 * s,
            false,
        )?,
        neutral_sm_med: make_format(
            dwrite,
            ui_font,
            locale,
            DWRITE_FONT_WEIGHT_MEDIUM,
            13.0 * s,
            false,
        )?,
        neutral_sm_semi: make_format(
            dwrite,
            ui_font,
            locale,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            13.0 * s,
            false,
        )?,
    })
}

/// Split before constructing any Direct2D geometry. Missing seconds are
/// represented by NaN, never by an invented measured value or coordinate.
fn measured_segments(values: &[f32]) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
    split_measurements(values, &[])
}

fn split_measurements<'a>(
    values: &'a [f32],
    breaks: &'a [bool],
) -> impl Iterator<Item = std::ops::Range<usize>> + 'a {
    let mut start = 0;
    std::iter::from_fn(move || {
        while start < values.len() && !values[start].is_finite() {
            start += 1;
        }
        let first = start;
        while start < values.len()
            && values[start].is_finite()
            && (start == first || !breaks.get(start).copied().unwrap_or(false))
        {
            start += 1;
        }
        (first != start).then_some(first..start)
    })
}

impl Painter {
    pub fn new(dpi: u32, font_scale_pct: u8) -> windows_core::Result<Self> {
        let clamped_scale = match font_scale_pct {
            95 | 100 | 110 => font_scale_pct,
            _ => 100,
        };
        // SAFETY: Standard D2D1 & DirectWrite factory initialization.
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

            let lang = velt_core::i18n::current_lang();
            let fmts = build_formats(&dwrite, lang, clamped_scale)?;

            let dashed_props = D2D1_STROKE_STYLE_PROPERTIES {
                dashStyle: D2D1_DASH_STYLE_CUSTOM,
                ..Default::default()
            };
            let dashed_style = factory
                .CreateStrokeStyle(&dashed_props, Some(&[5.0, 4.0]))
                .ok();
            let round_props = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 10.0,
                ..Default::default()
            };
            let round_style = factory.CreateStrokeStyle(&round_props, None).ok();
            Ok(Self {
                charts: RefCell::new(vec![None, None, None]),
                pixel_size: (0, 0),
                factory,
                dwrite,
                target: None,
                #[cfg(test)]
                offscreen_target: None,
                brush: None,
                dashed_style,
                round_style,
                bitmap_cache: HashMap::new(),
                bitmap_order: VecDeque::new(),
                text_width_cache: RefCell::new(std::array::from_fn(|_| HashMap::new())),
                text_width_order: RefCell::new(std::array::from_fn(|_| VecDeque::new())),
                text_layout_cache: RefCell::new(TextLayoutCache::new()),
                vector_icons: RefCell::new(HashMap::with_capacity(VECTOR_ICON_CAPACITY)),
                vector_icon_order: RefCell::new(VecDeque::with_capacity(VECTOR_ICON_CAPACITY)),
                utf16_buf: RefCell::new(Vec::with_capacity(512)),
                bgra_buf: RefCell::new(Vec::with_capacity(4096)),
                aa_mode: Cell::new(None),
                clip_depth: Rc::new(Cell::new(0)),
                opacity_depth: Rc::new(Cell::new(0)),
                measure_only: Cell::new(false),
                draw_retry: Cell::new(DrawRetry::Ready),
                opacity_layer: RefCell::new(None),
                backend: RenderBackend::Hardware,
                render_pref: RenderPreference::Auto,
                dpi: dpi.max(96),
                font_scale_pct: clamped_scale,
                lang,
                fmt_body: fmts.body,
                fmt_body_med: fmts.body_med,
                fmt_small: fmts.small,
                fmt_small_mono: fmts.small_mono,
                fmt_small_mono_wrap: fmts.small_mono_wrap,
                fmt_kpi: fmts.kpi,
                fmt_brand: fmts.brand,
                fmt_mono: fmts.mono,
                fmt_headline: fmts.headline,
                fmt_hero_figure: fmts.hero_figure,
                fmt_sub_figure: fmts.sub_figure,
                fmt_paper_brand: fmts.paper_brand,
                fmt_paper_edition: fmts.paper_edition,
                fmt_paper_caption: fmts.paper_caption,
                fmt_paper_value: fmts.paper_value,
                fmt_paper_strong: fmts.paper_strong,
                fmt_paper_reading: fmts.paper_reading,
                fmt_paper_reading_strong: fmts.paper_reading_strong,
                fmt_fluent_title: fmts.fluent_title,
                fmt_fluent_section: fmts.fluent_section,
                fmt_fluent_base: fmts.fluent_base,
                fmt_fluent_base_med: fmts.fluent_base_med,
                fmt_fluent_base_semi: fmts.fluent_base_semi,
                fmt_fluent_small: fmts.fluent_small,
                fmt_fluent_small_med: fmts.fluent_small_med,
                fmt_neutral_title: fmts.neutral_title,
                fmt_neutral_sm: fmts.neutral_sm,
                fmt_neutral_sm_med: fmts.neutral_sm_med,
                fmt_neutral_sm_semi: fmts.neutral_sm_semi,
            })
        }
    }

    pub fn font_scale(&self) -> f32 {
        self.font_scale_pct as f32 / 100.0
    }

    pub fn language(&self) -> ResolvedLang {
        self.lang
    }

    fn rebuild_formats(&mut self, lang: ResolvedLang, scale_pct: u8) {
        if let Ok(fmts) = build_formats(&self.dwrite, lang, scale_pct) {
            self.lang = lang;
            self.font_scale_pct = scale_pct;
            self.fmt_body = fmts.body;
            self.fmt_body_med = fmts.body_med;
            self.fmt_small = fmts.small;
            self.fmt_small_mono = fmts.small_mono;
            self.fmt_small_mono_wrap = fmts.small_mono_wrap;
            self.fmt_kpi = fmts.kpi;
            self.fmt_brand = fmts.brand;
            self.fmt_mono = fmts.mono;
            self.fmt_headline = fmts.headline;
            self.fmt_hero_figure = fmts.hero_figure;
            self.fmt_sub_figure = fmts.sub_figure;
            self.fmt_paper_brand = fmts.paper_brand;
            self.fmt_paper_edition = fmts.paper_edition;
            self.fmt_paper_caption = fmts.paper_caption;
            self.fmt_paper_value = fmts.paper_value;
            self.fmt_paper_strong = fmts.paper_strong;
            self.fmt_paper_reading = fmts.paper_reading;
            self.fmt_paper_reading_strong = fmts.paper_reading_strong;
            self.fmt_fluent_title = fmts.fluent_title;
            self.fmt_fluent_section = fmts.fluent_section;
            self.fmt_fluent_base = fmts.fluent_base;
            self.fmt_fluent_base_med = fmts.fluent_base_med;
            self.fmt_fluent_base_semi = fmts.fluent_base_semi;
            self.fmt_fluent_small = fmts.fluent_small;
            self.fmt_fluent_small_med = fmts.fluent_small_med;
            self.fmt_neutral_title = fmts.neutral_title;
            self.fmt_neutral_sm = fmts.neutral_sm;
            self.fmt_neutral_sm_med = fmts.neutral_sm_med;
            self.fmt_neutral_sm_semi = fmts.neutral_sm_semi;
            self.text_layout_cache.get_mut().clear();
            self.vector_icons.get_mut().clear();
            self.vector_icon_order.get_mut().clear();
            for map in self.text_width_cache.borrow_mut().iter_mut() {
                map.clear();
            }
            for order in self.text_width_order.borrow_mut().iter_mut() {
                order.clear();
            }
        }
    }

    pub fn set_font_scale(&mut self, scale_pct: u8) {
        let clamped = match scale_pct {
            95 | 100 | 110 => scale_pct,
            _ => 100,
        };
        if self.font_scale_pct == clamped {
            return;
        }
        self.rebuild_formats(self.lang, clamped);
    }

    /// Sets a broader font scale (85%..=160%) used by the taskbar monitor widget.
    pub fn set_widget_font_scale(&mut self, scale_pct: u8) {
        let clamped = scale_pct.clamp(85, 160);
        if self.font_scale_pct == clamped {
            return;
        }
        self.rebuild_formats(self.lang, clamped);
    }

    pub fn set_language(&mut self, lang: ResolvedLang) {
        if self.lang == lang {
            return;
        }
        self.rebuild_formats(lang, self.font_scale_pct);
    }

    #[cfg(test)]
    pub(crate) fn chart_revision(&self, slot: usize) -> Option<u64> {
        self.charts
            .borrow()
            .get(slot)?
            .as_ref()
            .map(|chart| chart.key.0)
    }

    pub(crate) fn viewport_dip(&self) -> (f32, f32) {
        let scale = 96.0 / self.dpi as f32;
        (
            self.pixel_size.0 as f32 * scale,
            self.pixel_size.1 as f32 * scale,
        )
    }

    pub fn dpi(&self) -> u32 {
        self.dpi
    }

    pub fn backend(&self) -> RenderBackend {
        self.backend
    }

    pub fn render_preference(&self) -> RenderPreference {
        self.render_pref
    }

    pub fn set_render_preference(&mut self, pref: RenderPreference) {
        if self.render_pref != pref {
            self.render_pref = pref;
            self.discard_resources();
        }
    }

    pub fn toggle_software(&mut self) {
        let next = match self.render_pref {
            RenderPreference::Software => RenderPreference::Auto,
            _ => RenderPreference::Software,
        };
        self.set_render_preference(next);
    }

    pub fn release_gpu_resources(&mut self) {
        self.discard_resources();
    }

    /// Cold-path cache trim invoked when the main window hides to the system tray.
    pub fn trim_caches(&mut self) {
        self.discard_resources();
        self.vector_icons.get_mut().shrink_to_fit();
        self.vector_icon_order.get_mut().shrink_to_fit();
        self.text_layout_cache.get_mut().clear_and_shrink();
    }

    pub fn discard_resources(&mut self) {
        self.vector_icons.get_mut().clear();
        self.vector_icon_order.get_mut().clear();
        self.text_layout_cache.get_mut().clear();
        self.bitmap_cache.clear();
        self.bitmap_cache.shrink_to_fit();
        self.bitmap_order.clear();
        self.bitmap_order.shrink_to_fit();
        for cache in self.text_width_cache.get_mut() {
            cache.clear();
            cache.shrink_to_fit();
        }
        for order in self.text_width_order.get_mut() {
            order.clear();
            order.shrink_to_fit();
        }
        let wide = self.utf16_buf.get_mut();
        wide.clear();
        wide.shrink_to(512);
        let bgra = self.bgra_buf.get_mut();
        bgra.clear();
        bgra.shrink_to(4096);
        self.charts
            .get_mut()
            .iter_mut()
            .for_each(|chart| *chart = None);
        self.pixel_size = (0, 0);
        self.aa_mode.set(None);
        self.clip_depth.set(0);
        self.opacity_depth.set(0);
        *self.opacity_layer.get_mut() = None;
        self.brush = None;
        self.target = None;
        #[cfg(test)]
        {
            self.offscreen_target = None;
        }
    }

    pub fn set_dpi(&mut self, dpi: u32) {
        self.vector_icons.get_mut().clear();
        self.vector_icon_order.get_mut().clear();
        self.dpi = dpi.max(96);
        if let Some(target) = &self.target {
            // SAFETY: target is a live ID2D1HwndRenderTarget owned by self; dpi >= 96.
            unsafe {
                target.SetDpi(self.dpi as f32, self.dpi as f32);
            }
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 || self.pixel_size == (width, height) {
            return;
        }
        if let Some(target) = &self.target {
            self.pixel_size = (width, height);
            let size = D2D_SIZE_U { width, height };
            // SAFETY: target is a live ID2D1HwndRenderTarget and size is non-zero.
            unsafe {
                if target.Resize(&size).is_err() {
                    self.discard_resources();
                }
            }
        }
    }

    pub fn ensure_target(&mut self, hwnd: HWND) -> windows_core::Result<()> {
        if self.target.is_some() {
            return Ok(());
        }

        let mut rc = RECT::default();
        // SAFETY: hwnd is a valid window handle and rc is a stack-allocated RECT.
        unsafe {
            let _ = GetClientRect(hwnd, &mut rc);
        }
        let width = (rc.right - rc.left).max(1) as u32;
        let height = (rc.bottom - rc.top).max(1) as u32;

        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U { width, height },
            presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
        };

        let make_props = |rt_type| D2D1_RENDER_TARGET_PROPERTIES {
            r#type: rt_type,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: self.dpi as f32,
            dpiY: self.dpi as f32,
            ..Default::default()
        };

        // Hardware first; automatically fall back to Direct2D software rasterization (headless Server / RDP).
        let (target, backend) = match self.render_pref {
            RenderPreference::Software => {
                // SAFETY: self.factory is a live ID2D1Factory; props and hwnd_props are valid stack structs.
                let sw = unsafe {
                    self.factory.CreateHwndRenderTarget(
                        &make_props(D2D1_RENDER_TARGET_TYPE_SOFTWARE),
                        &hwnd_props,
                    )?
                };
                (sw, RenderBackend::Software)
            }
            RenderPreference::Hardware | RenderPreference::Auto => {
                // SAFETY: self.factory is a live ID2D1Factory; props and hwnd_props are valid stack structs.
                let hw = unsafe {
                    self.factory.CreateHwndRenderTarget(
                        &make_props(D2D1_RENDER_TARGET_TYPE_HARDWARE),
                        &hwnd_props,
                    )
                };
                match hw {
                    Ok(t) => (t, RenderBackend::Hardware),
                    Err(_) => {
                        // SAFETY: self.factory is a live ID2D1Factory; software fallback uses valid stack structs.
                        let sw = unsafe {
                            self.factory.CreateHwndRenderTarget(
                                &make_props(D2D1_RENDER_TARGET_TYPE_SOFTWARE),
                                &hwnd_props,
                            )?
                        };
                        (sw, RenderBackend::Software)
                    }
                }
            }
        };

        // SAFETY: target was just created above and is valid on the UI thread.
        unsafe {
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
        }
        // SAFETY: target is valid and the brush color struct lives for the duration of the call.
        let brush = unsafe {
            target.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 1.0,
                },
                None,
            )?
        };

        self.pixel_size = (width, height);
        self.target = Some(target);
        self.brush = Some(brush);
        self.backend = backend;
        Ok(())
    }

    pub fn begin(&mut self, hwnd: HWND, clear_color: D2D1_COLOR_F) -> windows_core::Result<()> {
        self.ensure_target(hwnd)?;
        let mut rc = RECT::default();
        // SAFETY: hwnd is a valid window handle and rc is stack-allocated.
        if unsafe { GetClientRect(hwnd, &mut rc).is_ok() } {
            let cw = (rc.right - rc.left).max(0) as u32;
            let ch = (rc.bottom - rc.top).max(0) as u32;
            if cw > 0 && ch > 0 && self.pixel_size != (cw, ch) {
                self.resize(cw, ch);
                self.ensure_target(hwnd)?;
            }
        }
        self.aa_mode.set(None);
        self.clip_depth.set(0);
        if let Some(target) = &self.target {
            let (mut dx, mut dy) = (0.0f32, 0.0f32);
            // SAFETY: target is a live ID2D1HwndRenderTarget; BeginDraw/Clear are paired with end().
            unsafe {
                target.GetDpi(&mut dx, &mut dy);
                let target_dpi = self.dpi.max(96) as f32;
                if (dx - target_dpi).abs() > 0.01 || (dy - target_dpi).abs() > 0.01 {
                    target.SetDpi(target_dpi, target_dpi);
                }
                target.BeginDraw();
                target.Clear(Some(&clear_color));
            }
        }
        Ok(())
    }

    /// Consume one deferred repaint. Only a successful frame can rearm it.
    pub fn take_retry_paint(&self) -> bool {
        if self.draw_retry.get() != DrawRetry::Pending {
            return false;
        }
        self.draw_retry.set(DrawRetry::Spent);
        true
    }

    fn finish_draw(&mut self, result: windows_core::Result<()>) {
        if result.is_ok() {
            self.draw_retry.set(DrawRetry::Ready);
        } else {
            self.discard_resources();
            if self.draw_retry.get() == DrawRetry::Ready {
                self.draw_retry.set(DrawRetry::Pending);
            }
        }
    }

    pub fn end(&mut self) {
        debug_assert_eq!(
            self.opacity_depth.get(),
            0,
            "unbalanced D2D opacity layer at end()"
        );
        debug_assert_eq!(
            self.clip_depth.get(),
            0,
            "unbalanced D2D clip stack at end()"
        );
        if let Some(target) = &self.target {
            // SAFETY: target is a live ID2D1HwndRenderTarget with an active BeginDraw frame.
            let result = unsafe { target.EndDraw(None, None) };
            self.finish_draw(result);
        }
    }

    #[cfg(test)]
    fn active_target(&self) -> Option<&ID2D1RenderTarget> {
        if self.measure_only.get() {
            return None;
        }
        self.offscreen_target.as_ref().or(self.target.as_deref())
    }

    #[cfg(not(test))]
    fn active_target(&self) -> Option<&ID2D1RenderTarget> {
        if self.measure_only.get() {
            return None;
        }
        self.target.as_deref()
    }

    /// Run a layout pass with DirectWrite metrics but without painting into the live target.
    pub(crate) fn measure_only<T>(&self, f: impl FnOnce() -> T) -> T {
        struct Restore<'a>(&'a Cell<bool>, bool);
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                self.0.set(self.1);
            }
        }
        let _restore = Restore(&self.measure_only, self.measure_only.replace(true));
        f()
    }

    #[cfg(test)]
    pub(crate) fn d2d_factory(&self) -> &ID2D1Factory {
        &self.factory
    }

    #[cfg(test)]
    pub(crate) fn begin_offscreen(
        &mut self,
        target: ID2D1RenderTarget,
        width: u32,
        height: u32,
        clear_color: D2D1_COLOR_F,
    ) -> windows_core::Result<()> {
        self.discard_resources();
        // SAFETY: target is a freshly created offscreen Direct2D render target on this thread.
        let brush = unsafe {
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
            let dpi = self.dpi.max(96) as f32;
            target.SetDpi(dpi, dpi);
            let brush = target.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 1.0,
                },
                None,
            )?;
            target.BeginDraw();
            target.Clear(Some(&clear_color));
            brush
        };
        self.pixel_size = (width, height);
        self.aa_mode.set(None);
        self.clip_depth.set(0);
        self.offscreen_target = Some(target);
        self.brush = Some(brush);
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn end_offscreen(&mut self) -> windows_core::Result<()> {
        debug_assert_eq!(
            self.opacity_depth.get(),
            0,
            "unbalanced D2D opacity layer at end_offscreen()"
        );
        debug_assert_eq!(
            self.clip_depth.get(),
            0,
            "unbalanced D2D clip stack at end_offscreen()"
        );
        let res = if let Some(target) = &self.offscreen_target {
            // SAFETY: offscreen_target has an active BeginDraw frame started by begin_offscreen().
            unsafe { target.EndDraw(None, None) }
        } else {
            Ok(())
        };
        self.discard_resources();
        res
    }

    fn set_color(
        &self,
        color: &D2D1_COLOR_F,
    ) -> Option<(&ID2D1RenderTarget, &ID2D1SolidColorBrush)> {
        let target = self.active_target()?;
        let brush = self.brush.as_ref()?;
        // SAFETY: brush is a live ID2D1SolidColorBrush owned by self.
        unsafe {
            brush.SetColor(color);
        }
        Some((target, brush))
    }

    fn set_aa_mode(&self, target: &ID2D1RenderTarget, mode: D2D1_ANTIALIAS_MODE) {
        if self.aa_mode.get() != Some(mode) {
            self.aa_mode.set(Some(mode));
            // SAFETY: target is a live ID2D1RenderTarget owned by self.
            unsafe {
                target.SetAntialiasMode(mode);
            }
        }
    }

    #[inline(never)]
    pub fn fill_rect(&self, rect: Rect, color: &D2D1_COLOR_F) {
        if let Some((target, brush)) = self.set_color(color) {
            self.set_aa_mode(target, D2D1_ANTIALIAS_MODE_ALIASED);
            // SAFETY: target and brush are live resources from the same render target.
            unsafe {
                target.FillRectangle(&rect.to_d2d(), brush);
            }
        }
    }

    #[inline(never)]
    pub fn fill_vertical_gradient(&self, rect: Rect, top: &D2D1_COLOR_F, bottom: &D2D1_COLOR_F) {
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let Some(target) = self.active_target() else {
            return;
        };
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: *top,
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: *bottom,
            },
        ];
        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: Vector2 {
                X: rect.x,
                Y: rect.y,
            },
            endPoint: Vector2 {
                X: rect.x,
                Y: rect.y + rect.h,
            },
        };
        self.set_aa_mode(target, D2D1_ANTIALIAS_MODE_ALIASED);
        // SAFETY: target is live and stops slice is stack-allocated for the call.
        unsafe {
            if let Ok(collection) =
                target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                && let Ok(grad) = target.CreateLinearGradientBrush(&props, None, &collection)
            {
                target.FillRectangle(&rect.to_d2d(), &grad);
            } else if let Some(brush) = self.brush.as_ref() {
                brush.SetColor(bottom);
                target.FillRectangle(&rect.to_d2d(), brush);
            }
        }
    }

    /// Soft radial glow matching CSS `radial-gradient(rx ry at cx cy, color, transparent stop)`.
    /// The color fades to transparent at `stop` (e.g. 0.7) and stays transparent to the edge.
    #[inline(never)]
    pub fn fill_radial_glow(
        &self,
        center_x: f32,
        center_y: f32,
        radius_x: f32,
        radius_y: f32,
        color: &D2D1_COLOR_F,
        stop: f32,
    ) {
        if radius_x <= 0.0 || radius_y <= 0.0 || color.a <= 0.001 {
            return;
        }
        let Some(target) = self.active_target() else {
            return;
        };
        let clear = D2D1_COLOR_F {
            r: color.r,
            g: color.g,
            b: color.b,
            a: 0.0,
        };
        let stop = stop.clamp(0.05, 1.0);
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: *color,
            },
            D2D1_GRADIENT_STOP {
                position: stop,
                color: clear,
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: clear,
            },
        ];
        let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
            center: Vector2 {
                X: center_x,
                Y: center_y,
            },
            gradientOriginOffset: Vector2 { X: 0.0, Y: 0.0 },
            radiusX: radius_x,
            radiusY: radius_y,
        };
        let ellipse = D2D1_ELLIPSE {
            point: Vector2 {
                X: center_x,
                Y: center_y,
            },
            radiusX: radius_x,
            radiusY: radius_y,
        };
        self.set_aa_mode(target, D2D1_ANTIALIAS_MODE_ALIASED);
        // SAFETY: target is live and the stop slice is stack-allocated for the call.
        unsafe {
            if let Ok(collection) =
                target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                && let Ok(grad) = target.CreateRadialGradientBrush(&props, None, &collection)
            {
                target.FillEllipse(&ellipse, &grad);
            }
        }
    }

    /// Draws the signature Horizon curve: a smooth cubic Bezier telemetry ridge whose
    /// underside is filled with `sheet_color` (seamlessly carving the edge between the
    /// sky above and the editorial sheet below) with a crisp peak stroke and soft glow.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub fn draw_horizon_curve(
        &self,
        slot: usize,
        revision: u64,
        rect: Rect,
        values: &[f32],
        max_val: f32,
        sheet_color: D2D1_COLOR_F,
        stroke_color: D2D1_COLOR_F,
        glow_color: D2D1_COLOR_F,
    ) {
        if rect.w <= 1.0 || rect.h <= 1.0 {
            return;
        }
        let Some(target) = self.active_target() else {
            return;
        };
        let Some(brush) = self.brush.as_ref() else {
            return;
        };
        if values.len() < 2 || max_val <= 0.0 {
            return;
        }

        let big = rect.h > 60.0;
        let plot = horizon_plot(rect);
        let curve_w = plot.w;
        let x_now = plot.x + plot.w;
        let n = values.len();
        let step_x = curve_w / (n - 1) as f32;

        let pt = |i: usize| -> Vector2 {
            let v = values[i];
            let norm = if v.is_finite() {
                (v / max_val).clamp(0.0, 1.0)
            } else {
                0.0
            };
            Vector2 {
                X: rect.x + i as f32 * step_x,
                Y: plot.y + (1.0 - norm) * plot.h,
            }
        };
        let current = values[n - 1].is_finite().then(|| pt(n - 1));

        let key = (
            revision,
            [
                rect.x.to_bits(),
                rect.y.to_bits(),
                rect.w.to_bits(),
                rect.h.to_bits(),
                max_val.to_bits(),
            ],
        );
        let mut charts = self.charts.borrow_mut();
        if slot >= charts.len() {
            charts.resize_with(slot + 1, || None);
        }
        let cached = &mut charts[slot];
        if cached.as_ref().is_none_or(|c| c.key != key) {
            // SAFETY: factory owns both geometries; sinks close before rendering.
            let built = unsafe {
                (|| -> windows_core::Result<ChartGeometry> {
                    let area = self.factory.CreatePathGeometry()?;
                    let line = self.factory.CreatePathGeometry()?;
                    let asink = area.Open()?;
                    let lsink = line.Open()?;

                    // The sheet is one continuous background. Only the telemetry stroke
                    // breaks at missing seconds; gaps get no stroke, halo or live dot.
                    let mut previous: Option<Vector2> = None;
                    for run in measured_segments(values) {
                        let p0 = pt(run.start);
                        let last = run.end - 1;
                        if let Some(end) = previous {
                            let mid = (end.X + p0.X) * 0.5;
                            asink.AddBezier(&D2D1_BEZIER_SEGMENT {
                                point1: Vector2 { X: mid, Y: end.Y },
                                point2: Vector2 { X: mid, Y: p0.Y },
                                point3: p0,
                            });
                        } else {
                            asink.BeginFigure(
                                Vector2 {
                                    X: rect.x,
                                    Y: rect.y + rect.h + 1.,
                                },
                                D2D1_FIGURE_BEGIN_FILLED,
                            );
                            asink.AddLine(Vector2 { X: rect.x, Y: p0.Y });
                            asink.AddLine(p0);
                        }
                        lsink.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);

                        // Smooth Catmull-Rom -> Cubic Bezier segments (tension 0.18).
                        let tension = 0.18_f32;
                        for i in run.start..last {
                            let p_prev = pt(i.saturating_sub(1).max(run.start));
                            let p_cur = pt(i);
                            let p_next = pt(i + 1);
                            let p_after = pt((i + 2).min(last));

                            let c1 = Vector2 {
                                X: p_cur.X + (p_next.X - p_prev.X) * tension,
                                Y: (p_cur.Y + (p_next.Y - p_prev.Y) * tension)
                                    .clamp(p_cur.Y.min(p_next.Y), p_cur.Y.max(p_next.Y)),
                            };
                            let c2 = Vector2 {
                                X: p_next.X - (p_after.X - p_cur.X) * tension,
                                Y: (p_next.Y - (p_after.Y - p_cur.Y) * tension)
                                    .clamp(p_cur.Y.min(p_next.Y), p_cur.Y.max(p_next.Y)),
                            };
                            let seg = D2D1_BEZIER_SEGMENT {
                                point1: c1,
                                point2: c2,
                                point3: p_next,
                            };
                            asink.AddBezier(&seg);
                            lsink.AddBezier(&seg);
                        }

                        previous = Some(pt(last));
                        lsink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                    if let Some(end) = previous {
                        let right = rect.x + rect.w;
                        asink.AddLine(Vector2 { X: right, Y: end.Y });
                        asink.AddLine(Vector2 {
                            X: right,
                            Y: rect.y + rect.h + 1.,
                        });
                        asink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    }
                    asink.Close()?;
                    lsink.Close()?;
                    Ok(ChartGeometry { key, area, line })
                })()
            };
            *cached = built.ok();
        }
        if let Some(chart) = cached {
            self.set_aa_mode(target, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            let stroke_w = if big { 1.6 } else { 1.3 };
            let glow_w = if big { 3.8 } else { 2.4 };
            // SAFETY: geometries are closed and target/brush belong to this painter.
            unsafe {
                brush.SetColor(&sheet_color);
                target.FillGeometry(&chart.area, brush, None);

                // Precision bottom time ruler ticks on tall Horizon curves
                if big {
                    let tick_count = 30usize;
                    for i in 0..=tick_count {
                        let tx = (rect.x + (i as f32 / tick_count as f32) * curve_w).round() + 0.5;
                        let major = i % 5 == 0;
                        let tall = if major { 6.0 } else { 3.0 };
                        let tick_col = D2D1_COLOR_F {
                            a: stroke_color.a * if major { 0.26 } else { 0.11 },
                            ..stroke_color
                        };
                        brush.SetColor(&tick_col);
                        target.DrawLine(
                            Vector2 {
                                X: tx,
                                Y: rect.y + rect.h - tall,
                            },
                            Vector2 {
                                X: tx,
                                Y: rect.y + rect.h,
                            },
                            brush,
                            1.0,
                            None,
                        );
                    }
                }

                if glow_color.a > 0.005 {
                    let soft_glow = D2D1_COLOR_F {
                        a: glow_color.a * 0.45,
                        ..glow_color
                    };
                    brush.SetColor(&soft_glow);
                    target.DrawGeometry(&chart.line, brush, glow_w, self.round_style.as_ref());
                }
                brush.SetColor(&stroke_color);
                target.DrawGeometry(&chart.line, brush, stroke_w, self.round_style.as_ref());

                for run in measured_segments(values).filter(|r| r.len() == 1 && r.end < n) {
                    let p = pt(run.start);
                    target.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: p,
                            radiusX: 1.8,
                            radiusY: 1.8,
                        },
                        brush,
                    );
                }
                let Some(p_end) = current else {
                    return;
                };
                // Future waterline extension (0.20 alpha)
                let future_col = D2D1_COLOR_F {
                    a: stroke_color.a * 0.20,
                    ..stroke_color
                };
                brush.SetColor(&future_col);
                target.DrawLine(
                    Vector2 {
                        X: x_now,
                        Y: p_end.Y,
                    },
                    Vector2 {
                        X: rect.x + rect.w,
                        Y: p_end.Y,
                    },
                    brush,
                    stroke_w,
                    None,
                );

                // Signature Live "Now" Dot at (x_now, p_end.Y)
                let dot_r = if big { 3.5 } else { 2.5 };
                let halo_r = if big { 7.5 } else { 5.0 };
                let pulse_col = D2D1_COLOR_F {
                    a: stroke_color.a * 0.16,
                    ..stroke_color
                };
                brush.SetColor(&pulse_col);
                target.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            X: x_now,
                            Y: p_end.Y,
                        },
                        radiusX: halo_r,
                        radiusY: halo_r,
                    },
                    brush,
                );
                brush.SetColor(&sheet_color);
                target.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            X: x_now,
                            Y: p_end.Y,
                        },
                        radiusX: dot_r + 2.0,
                        radiusY: dot_r + 2.0,
                    },
                    brush,
                );
                brush.SetColor(&stroke_color);
                target.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            X: x_now,
                            Y: p_end.Y,
                        },
                        radiusX: dot_r,
                        radiusY: dot_r,
                    },
                    brush,
                );
            }
        }
    }

    /// The animated mark scales a rounded bar vertically, including its end caps.
    /// Pixel-snapping both edges here makes small changes jump two pixels at once.
    pub(crate) fn fill_meter_bar(&self, rect: Rect, scale_y: f32, color: &D2D1_COLOR_F) {
        let Some((target, brush)) = self.set_color(color) else {
            return;
        };
        self.set_aa_mode(target, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        let inset = rect.h * (1. - scale_y) * 0.5;
        let bar = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: rect.x,
                right: rect.x + rect.w,
                top: rect.y + inset,
                bottom: rect.y + rect.h - inset,
            },
            radiusX: rect.w * 0.5,
            radiusY: rect.w * 0.5 * scale_y,
        };
        // SAFETY: target and brush are live for this frame; the bar is stack-local.
        unsafe { target.FillRoundedRectangle(&bar, brush) };
    }

    #[inline(never)]
    pub fn fill_rounded_rect(&self, rect: Rect, radius: f32, color: &D2D1_COLOR_F) {
        if let Some(canvas) = self.vector_canvas() {
            canvas.fill_rounded_rect(rect, radius, color);
        }
    }

    #[inline(never)]
    pub fn stroke_rounded_rect(&self, rect: Rect, radius: f32, width: f32, color: &D2D1_COLOR_F) {
        if let Some(canvas) = self.vector_canvas() {
            canvas.stroke_rounded_rect(rect, radius, width, color);
        }
    }

    #[inline(never)]
    pub fn draw_shadow_rounded_rect(&self, rect: Rect, radius: f32, alpha_scale: f32) {
        for (expand, alpha) in [(6.0, 0.035), (3.0, 0.06), (1.0, 0.09)] {
            let sr = Rect::new(
                rect.x - expand,
                rect.y - expand + 2.0,
                rect.w + expand * 2.0,
                rect.h + expand * 2.0,
            );
            self.fill_rounded_rect(
                sr,
                radius + expand * 0.5,
                &D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: alpha * alpha_scale,
                },
            );
        }
    }

    #[inline(never)]
    pub fn draw_line(&self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: &D2D1_COLOR_F) {
        if let Some((target, brush)) = self.set_color(color) {
            self.set_aa_mode(
                target,
                if x0 == x1 || y0 == y1 {
                    D2D1_ANTIALIAS_MODE_ALIASED
                } else {
                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE
                },
            );
            // SAFETY: target and brush are live resources from the same render target.
            unsafe {
                target.DrawLine(
                    Vector2 { X: x0, Y: y0 },
                    Vector2 { X: x1, Y: y1 },
                    brush,
                    width,
                    None,
                );
            }
        }
    }

    #[inline(never)]
    pub fn draw_chevron(&self, rect: Rect, expanded: bool, color: &D2D1_COLOR_F) {
        if let Some((target, brush)) = self.set_color(color) {
            self.set_aa_mode(target, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            let cx = (rect.x + rect.w * 0.5).round();
            let cy = (rect.y + rect.h * 0.5).round();
            let stroke_style = self.round_style.as_ref();
            let (p0, p1, p2) = if expanded {
                (
                    Vector2 {
                        X: cx - 4.2,
                        Y: cy - 2.0,
                    },
                    Vector2 { X: cx, Y: cy + 2.4 },
                    Vector2 {
                        X: cx + 4.2,
                        Y: cy - 2.0,
                    },
                )
            } else {
                (
                    Vector2 {
                        X: cx - 2.0,
                        Y: cy - 4.2,
                    },
                    Vector2 { X: cx + 2.4, Y: cy },
                    Vector2 {
                        X: cx - 2.0,
                        Y: cy + 4.2,
                    },
                )
            };
            // SAFETY: target, brush, and optional round_style are live resources from the same factory/target.
            unsafe {
                target.DrawLine(p0, p1, brush, 1.75, stroke_style);
                target.DrawLine(p1, p2, brush, 1.75, stroke_style);
            }
        }
    }

    #[inline(never)]
    pub fn draw_sparkline(
        &self,
        rect: Rect,
        values: &[f32],
        max_val: f32,
        width: f32,
        color: D2D1_COLOR_F,
    ) {
        if values.len() < 2 || max_val <= 0.0 || rect.w <= 2.0 || rect.h <= 2.0 {
            return;
        }
        let step_x = rect.w / (values.len() - 1) as f32;
        if let Some((target, brush)) = self.set_color(&color) {
            self.set_aa_mode(target, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            // SAFETY: target and brush are active render resources from the same target.
            unsafe {
                for segment in measured_segments(values) {
                    let mut previous = None;
                    for i in segment {
                        let cur = Vector2 {
                            X: rect.x + i as f32 * step_x,
                            Y: rect.y + rect.h - (values[i].clamp(0.0, max_val) / max_val) * rect.h,
                        };
                        if let Some(prev) = previous {
                            target.DrawLine(prev, cur, brush, width, None);
                        }
                        previous = Some(cur);
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    pub fn draw_ring_progress(
        &self,
        cx: f32,
        cy: f32,
        radius: f32,
        thickness: f32,
        pct: f32,
        track: D2D1_COLOR_F,
        fill: D2D1_COLOR_F,
    ) {
        const SEGS: usize = 24;
        let step = std::f32::consts::TAU / SEGS as f32;
        let start = -std::f32::consts::FRAC_PI_2;
        let draw_arc = |segs: usize, color: D2D1_COLOR_F| {
            if segs == 0 {
                return;
            }
            if let Some((target, brush)) = self.set_color(&color) {
                self.set_aa_mode(target, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                // SAFETY: target and brush are active render resources from the same target.
                unsafe {
                    let mut a = start;
                    let mut prev = Vector2 {
                        X: cx + radius * a.cos(),
                        Y: cy + radius * a.sin(),
                    };
                    for _ in 0..segs {
                        a += step;
                        let cur = Vector2 {
                            X: cx + radius * a.cos(),
                            Y: cy + radius * a.sin(),
                        };
                        target.DrawLine(prev, cur, brush, thickness, None);
                        prev = cur;
                    }
                }
            }
        };
        draw_arc(SEGS, track);
        let active_segs = ((pct.clamp(0.0, 100.0) / 100.0) * SEGS as f32).round() as usize;
        draw_arc(active_segs.min(SEGS), fill);
    }

    #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_smooth_progress_ring(
        &self,
        cx: f32,
        cy: f32,
        radius: f32,
        stroke: f32,
        ratio: f32,
        track: D2D1_COLOR_F,
        fill: D2D1_COLOR_F,
    ) {
        if radius <= 0.0 || stroke <= 0.0 {
            return;
        }
        let ratio = if ratio.is_finite() {
            ratio.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let Some((target, brush)) = self.set_color(if ratio == 1.0 { &fill } else { &track })
        else {
            return;
        };
        self.set_aa_mode(target, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        // SAFETY: target, brush and the geometry sink belong to this painter on the UI thread.
        unsafe {
            target.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2 { X: cx, Y: cy },
                    radiusX: radius,
                    radiusY: radius,
                },
                brush,
                stroke,
                None,
            );
            if !(0.0 < ratio && ratio < 1.0) {
                return;
            }
            let Ok(path) = self.factory.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = path.Open() else { return };
            let angle = std::f32::consts::TAU * ratio;
            sink.BeginFigure(
                Vector2 {
                    X: cx,
                    Y: cy - radius,
                },
                D2D1_FIGURE_BEGIN_HOLLOW,
            );
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: Vector2 {
                    X: cx + radius * angle.sin(),
                    Y: cy - radius * angle.cos(),
                },
                size: D2D_SIZE_F {
                    width: radius,
                    height: radius,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: if ratio > 0.5 {
                    D2D1_ARC_SIZE_LARGE
                } else {
                    D2D1_ARC_SIZE_SMALL
                },
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            if sink.Close().is_ok() {
                brush.SetColor(&fill);
                target.DrawGeometry(&path, brush, stroke, self.round_style.as_ref());
            }
        }
    }

    /// Draws an open 240-degree dial gauge arc (150° clockwise to 390°).
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    pub fn draw_arc_gauge(
        &self,
        cx: f32,
        cy: f32,
        radius: f32,
        thickness: f32,
        pct: f32,
        track: D2D1_COLOR_F,
        fill: D2D1_COLOR_F,
    ) {
        const SEGS: usize = 24;
        let start = 150.0_f32.to_radians();
        let sweep = 240.0_f32.to_radians();
        let step = sweep / SEGS as f32;
        let draw_arc = |segs: usize, color: D2D1_COLOR_F| {
            if segs == 0 {
                return;
            }
            if let Some((target, brush)) = self.set_color(&color) {
                self.set_aa_mode(target, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                // SAFETY: target and brush are active render resources from the same target.
                unsafe {
                    let mut a = start;
                    let mut prev = Vector2 {
                        X: cx + radius * a.cos(),
                        Y: cy + radius * a.sin(),
                    };
                    for _ in 0..segs {
                        a += step;
                        let cur = Vector2 {
                            X: cx + radius * a.cos(),
                            Y: cy + radius * a.sin(),
                        };
                        target.DrawLine(prev, cur, brush, thickness, None);
                        prev = cur;
                    }
                }
            }
        };
        draw_arc(SEGS, track);
        let active_segs = ((pct.clamp(0.0, 100.0) / 100.0) * SEGS as f32).round() as usize;
        draw_arc(active_segs.min(SEGS), fill);
    }

    #[inline(never)]
    pub fn push_clip(&self, rect: Rect) -> ClipGuard {
        let target = if let Some(target) = self.active_target() {
            self.clip_depth.set(self.clip_depth.get() + 1);
            // SAFETY: target is active between begin() and end(); popped by ClipGuard::drop().
            unsafe {
                target.PushAxisAlignedClip(
                    &D2D_RECT_F {
                        left: rect.x,
                        top: rect.y,
                        right: rect.x + rect.w,
                        bottom: rect.y + rect.h,
                    },
                    D2D1_ANTIALIAS_MODE_ALIASED,
                );
            }
            Some(target.clone())
        } else {
            None
        };
        ClipGuard {
            target,
            clip_depth: Rc::clone(&self.clip_depth),
        }
    }

    /// Offset a readout without recomputing its layout; clips and layers stay in viewport coordinates.
    pub(crate) fn translate_y(&self, dy: f32) -> Option<TranslationGuard> {
        self.translate(0.0, dy)
    }

    pub(crate) fn translate(&self, dx: f32, dy: f32) -> Option<TranslationGuard> {
        self.scale_and_translate(1.0, dx, dy)
    }

    /// Keep the native widget layout intact even when its preview is smaller.
    pub(crate) fn fit_preview(&self, stage: Rect, w: f32, h: f32) -> Option<TranslationGuard> {
        let scale = (stage.w / w).min(stage.h / h).min(1.0);
        self.scale_and_translate(
            scale,
            (stage.x + (stage.w - w * scale) * 0.5).round(),
            (stage.y + (stage.h - h * scale) * 0.5).round(),
        )
    }

    fn scale_and_translate(&self, scale: f32, dx: f32, dy: f32) -> Option<TranslationGuard> {
        if scale == 1.0 && dx == 0.0 && dy == 0.0 {
            return None;
        }
        let target = self.active_target()?;
        let mut original = Matrix3x2::default();
        // SAFETY: The target is live, and its transform is restored by the guard before EndDraw.
        unsafe {
            target.GetTransform(&mut original);
            target.SetTransform(&Matrix3x2 {
                M11: original.M11 * scale,
                M12: original.M12 * scale,
                M21: original.M21 * scale,
                M22: original.M22 * scale,
                M31: original.M31 + dx,
                M32: original.M32 + dy,
            });
        }
        Some(TranslationGuard {
            target: target.clone(),
            original,
        })
    }

    pub fn clip_depth(&self) -> u32 {
        self.clip_depth.get()
    }

    /// Composites a bounded, non-overlapping batch such as a fading list row.
    /// The layer belongs to the current target and is reused across rows/frames.
    pub(crate) fn push_opacity(&self, bounds: Rect, opacity: f32) -> Option<OpacityGuard> {
        if opacity >= 1.0 || bounds.w <= 0.0 || bounds.h <= 0.0 {
            return None;
        }
        let target = self.active_target()?;
        debug_assert_eq!(self.opacity_depth.get(), 0, "nested D2D opacity layer");
        let mut cache = self.opacity_layer.borrow_mut();
        let text_aa;
        // SAFETY: The target is live; the layer is drawn and popped before EndDraw.
        unsafe {
            if cache.is_none() {
                *cache = Some(target.CreateLayer(None).ok()?);
            }
            let params = D2D1_LAYER_PARAMETERS {
                contentBounds: D2D_RECT_F {
                    left: bounds.x,
                    top: bounds.y,
                    right: bounds.x + bounds.w,
                    bottom: bounds.y + bounds.h,
                },
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_ALIASED,
                maskTransform: Matrix3x2 {
                    M11: 1.0,
                    M22: 1.0,
                    ..Default::default()
                },
                opacity: opacity.clamp(0.0, 1.0),
                layerOptions: D2D1_LAYER_OPTIONS_NONE,
                ..Default::default()
            };
            text_aa = target.GetTextAntialiasMode();
            target.PushLayer(&params, cache.as_ref());
            // ClearType assumes an opaque destination; the backing layer is transparent.
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        }
        self.opacity_depth.set(1);
        Some(OpacityGuard {
            target: target.clone(),
            depth: Rc::clone(&self.opacity_depth),
            text_aa,
        })
    }

    #[inline(never)]
    pub fn fill_circle(&self, cx: f32, cy: f32, r: f32, color: &D2D1_COLOR_F) {
        if let Some(canvas) = self.vector_canvas() {
            canvas.fill_circle(cx, cy, r, color);
        }
    }

    #[inline(never)]
    pub fn stroke_circle(&self, cx: f32, cy: f32, r: f32, width: f32, color: &D2D1_COLOR_F) {
        if let Some(canvas) = self.vector_canvas() {
            canvas.stroke_circle(cx, cy, r, width, color);
        }
    }

    /// Filled ellipse inscribed in `rect` (stadium approximation for wide ovals,
    /// exact circle for squares).
    #[inline]
    pub fn fill_ellipse_rect(&self, rect: Rect, color: &D2D1_COLOR_F) {
        self.fill_rounded_rect(rect, rect.h.min(rect.w) * 0.5, color);
    }

    /// Outlined ellipse inscribed in `rect`.
    #[inline]
    pub fn stroke_ellipse_rect(&self, rect: Rect, width: f32, color: &D2D1_COLOR_F) {
        self.stroke_rounded_rect(rect, rect.h.min(rect.w) * 0.5, width, color);
    }

    fn vector_canvas(&self) -> Option<VectorCanvas<'_>> {
        let target = self.active_target()?;
        let brush = self.brush.as_ref()?;
        self.set_aa_mode(target, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        Some(VectorCanvas {
            factory: &self.factory,
            target,
            brush,
            round_style: self.round_style.as_ref(),
        })
    }

    #[inline(never)]
    pub fn draw_sidebar_icon(&self, icon: SidebarIcon, rect: Rect, color: D2D1_COLOR_F) {
        self.draw_vector_icon(VectorIcon::Sidebar(icon), rect, [color; 3]);
    }

    #[inline(never)]
    pub fn draw_ui_glyph(&self, glyph: UiGlyph, rect: Rect, color: D2D1_COLOR_F) {
        self.draw_vector_icon(VectorIcon::Glyph(glyph), rect, [color; 3]);
    }

    fn draw_vector_icon(&self, icon: VectorIcon, rect: Rect, colors: [D2D1_COLOR_F; 3]) {
        let Some(target) = self.active_target() else {
            return;
        };
        // Integer DIP translations must also land on integer device pixels.
        let mut a = self.dpi;
        let mut b = 96;
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let period = (96 / a) as f32;
        let local = Rect::new(
            rect.x.rem_euclid(period),
            rect.y.rem_euclid(period),
            rect.w,
            rect.h,
        );
        let key = VectorIconKey {
            icon,
            rect: [
                local.x.to_bits(),
                local.y.to_bits(),
                rect.w.to_bits(),
                rect.h.to_bits(),
            ],
            colors: colors.map(|c| [c.r.to_bits(), c.g.to_bits(), c.b.to_bits(), c.a.to_bits()]),
            dpi: self.dpi,
        };
        let mut cache = self.vector_icons.borrow_mut();
        if !cache.contains_key(&key) {
            let Ok(bitmap) = self.rasterize_icon(icon, local, colors) else {
                if let Some(canvas) = self.vector_canvas() {
                    canvas.draw_icon(icon, rect, colors);
                }
                return;
            };
            let mut order = self.vector_icon_order.borrow_mut();
            if cache.len() == VECTOR_ICON_CAPACITY
                && let Some(oldest) = order.pop_front()
            {
                cache.remove(&oldest);
            }
            order.push_back(key);
            cache.insert(key, bitmap);
        }
        if let Some(cached) = cache.get(&key) {
            let left = rect.x - local.x + cached.bounds.x;
            let top = rect.y - local.y + cached.bounds.y;
            let dest = D2D_RECT_F {
                left,
                top,
                right: left + cached.bounds.w,
                bottom: top + cached.bounds.h,
            };
            // SAFETY: bitmap belongs to a compatible target and dest preserves its pixel grid.
            unsafe {
                target.DrawBitmap(
                    &cached.bitmap,
                    Some(&dest),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
        }
    }

    fn rasterize_icon(
        &self,
        icon: VectorIcon,
        rect: Rect,
        colors: [D2D1_COLOR_F; 3],
    ) -> windows_core::Result<IconBitmap> {
        let Some(target) = self.active_target() else {
            return Err(windows_core::Error::from_hresult(
                windows::Win32::Foundation::E_FAIL,
            ));
        };
        let scale = self.dpi as f32 / 96.0;
        let left = ((rect.x - 2.0) * scale).floor();
        let top = ((rect.y - 2.0) * scale).floor();
        let size = D2D_SIZE_U {
            width: (((rect.x + rect.w + 2.0) * scale).ceil() - left) as u32,
            height: (((rect.y + rect.h + 2.0) * scale).ceil() - top) as u32,
        };
        let bounds = Rect::new(
            left / scale,
            top / scale,
            size.width as f32 / scale,
            size.height as f32 / scale,
        );
        // SAFETY: target is live; compatible target owns its bitmap and brush on this UI thread.
        unsafe {
            let offscreen = target.CreateCompatibleRenderTarget(
                None,
                Some(&size),
                None,
                D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
            )?;
            let brush = offscreen.CreateSolidColorBrush(&colors[0], None)?;
            offscreen.SetTransform(&Matrix3x2 {
                M11: 1.0,
                M12: 0.0,
                M21: 0.0,
                M22: 1.0,
                M31: -bounds.x,
                M32: -bounds.y,
            });
            offscreen.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            offscreen.BeginDraw();
            offscreen.Clear(Some(&D2D1_COLOR_F::default()));
            VectorCanvas {
                factory: &self.factory,
                target: &offscreen,
                brush: &brush,
                round_style: self.round_style.as_ref(),
            }
            .draw_icon(icon, rect, colors);
            offscreen.EndDraw(None, None)?;
            Ok(IconBitmap {
                bitmap: offscreen.GetBitmap()?,
                bounds,
            })
        }
    }

    #[inline(never)]
    pub fn draw_text(
        &self,
        text: &str,
        rect: Rect,
        style: FontStyle,
        align: TextAlign,
        color: &D2D1_COLOR_F,
    ) {
        let Some((target, brush)) = self.set_color(color) else {
            return;
        };
        let bounds = rect.to_d2d();
        let Ok(layout) = self.text_layout(text, style, rect.w.round(), rect.h.round(), align)
        else {
            return;
        };
        // SAFETY: layout, target and brush are live on the UI thread.
        unsafe {
            target.DrawTextLayout(
                Vector2 {
                    X: bounds.left,
                    Y: bounds.top,
                },
                &layout,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
    }

    #[inline(never)]
    pub(crate) fn draw_fitted_text(&self, text: &str, rect: Rect, color: D2D1_COLOR_F) {
        let width = (self.measure_text_width(text, FontStyle::SmallMono) + 2.0).max(1.0);
        let height = (14.5 * self.font_scale()).max(12.0);
        let scale = (rect.w / width).min(rect.h / height).min(1.0);
        if scale <= 0.0 {
            return;
        }
        let Some(target) = self.active_target() else {
            return;
        };
        let mut original = Matrix3x2::default();
        // SAFETY: target is live; the temporary text transform is restored before returning.
        unsafe {
            target.GetTransform(&mut original);
            target.SetTransform(&Matrix3x2 {
                M11: scale,
                M12: 0.0,
                M21: 0.0,
                M22: scale,
                M31: original.M31 + rect.x + (rect.w - width * scale) * 0.5,
                M32: original.M32 + rect.y + (rect.h - height * scale) * 0.5,
            });
        }
        self.draw_text(
            text,
            Rect::new(0.0, 0.0, width, height),
            FontStyle::SmallMono,
            TextAlign::Center,
            &color,
        );
        // SAFETY: restores the live target's transform saved above.
        unsafe {
            target.SetTransform(&original);
        }
    }

    pub fn draw_area_chart(
        &self,
        slot: usize,
        revision: u64,
        rect: Rect,
        values: &[f32],
        max_val: f32,
        colors: ChartColors,
    ) {
        self.draw_area_chart_x(slot, revision, rect, (values, &[], &[]), max_val, colors);
    }

    /// Draws a dashed curve overlay without gridlines or area fill.
    pub fn draw_dashed_line_chart(
        &self,
        slot: usize,
        revision: u64,
        rect: Rect,
        values: &[f32],
        max_val: f32,
        color: D2D1_COLOR_F,
    ) {
        let transparent = D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        };
        self.draw_chart_inner(
            slot,
            revision,
            rect,
            (values, &[], &[]),
            max_val,
            ChartColors {
                stroke: color,
                fill: transparent,
                grid: transparent,
            },
            true,
        );
    }

    /// Explicit normalized X positions share the same revision contract as sample values.
    pub(crate) fn draw_area_chart_x(
        &self,
        slot: usize,
        revision: u64,
        rect: Rect,
        series: (&[f32], &[f32], &[bool]),
        max_val: f32,
        colors: ChartColors,
    ) {
        self.draw_chart_inner(slot, revision, rect, series, max_val, colors, false);
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn draw_chart_inner(
        &self,
        slot: usize,
        revision: u64,
        rect: Rect,
        series: (&[f32], &[f32], &[bool]),
        max_val: f32,
        colors: ChartColors,
        dashed_only: bool,
    ) {
        let (values, x_positions, breaks) = series;
        let ChartColors { stroke, fill, grid } = colors;
        if !dashed_only
            && grid.a > 0.0
            && let (Some(target), Some(brush)) = (self.active_target(), self.brush.as_ref())
        {
            self.set_aa_mode(target, D2D1_ANTIALIAS_MODE_ALIASED);
            // SAFETY: target, brush, and dashed_style belong to this painter.
            unsafe {
                brush.SetColor(&grid);
                for i in 1..=3 {
                    let y = (rect.y + (rect.h / 4.0) * i as f32).round() + 0.5;
                    target.DrawLine(
                        Vector2 { X: rect.x, Y: y },
                        Vector2 {
                            X: rect.x + rect.w,
                            Y: y,
                        },
                        brush,
                        1.0,
                        self.dashed_style.as_ref(),
                    );
                }
                if rect.w >= 180.0 {
                    let v_grid = D2D1_COLOR_F {
                        a: grid.a * 0.65,
                        ..grid
                    };
                    brush.SetColor(&v_grid);
                    for i in 1..=4 {
                        let x = (rect.x + (rect.w / 5.0) * i as f32).round() + 0.5;
                        target.DrawLine(
                            Vector2 { X: x, Y: rect.y },
                            Vector2 {
                                X: x,
                                Y: rect.y + rect.h,
                            },
                            brush,
                            1.0,
                            self.dashed_style.as_ref(),
                        );
                    }
                }
            }
        }
        if values.len() < 2 || max_val <= 0.0 || rect.w <= 1.0 || rect.h <= 1.0 {
            return;
        }
        let Some(target) = self.active_target() else {
            return;
        };
        let Some(brush) = self.brush.as_ref() else {
            return;
        };

        let pad_y = if dashed_only {
            0.0
        } else {
            (rect.h * 0.1).min(10.0)
        };
        let usable_h = (rect.h - pad_y * 2.0).max(1.0);
        let slots = (values.len() - 1).max(1) as f32;
        let step_x = rect.w / slots;

        let point_at = |idx: usize, val: f32| -> Vector2 {
            let norm = (val / max_val).clamp(0.0, 1.0);
            Vector2 {
                X: rect.x
                    + x_positions
                        .get(idx)
                        .map_or(idx as f32 * step_x, |x| x * rect.w),
                Y: rect.y + rect.h - pad_y - norm * usable_h,
            }
        };

        let key = (
            revision,
            [
                rect.x.to_bits(),
                rect.y.to_bits(),
                rect.w.to_bits(),
                rect.h.to_bits(),
                max_val.to_bits(),
            ],
        );
        let mut charts = self.charts.borrow_mut();
        if slot >= charts.len() {
            charts.resize_with(slot + 1, || None);
        }
        let cached = &mut charts[slot];
        if cached.as_ref().is_none_or(|chart| chart.key != key) {
            // SAFETY: factory owns both paths; sinks close before rendering.
            let geometry = unsafe {
                (|| -> windows_core::Result<ChartGeometry> {
                    let area = self.factory.CreatePathGeometry()?;
                    if !dashed_only {
                        let sink = area.Open()?;
                        for run in split_measurements(values, breaks).filter(|r| r.len() >= 2) {
                            let start = point_at(run.start, 0.0).X;
                            let end = point_at(run.end - 1, 0.0).X;
                            sink.BeginFigure(
                                Vector2 {
                                    X: start,
                                    Y: rect.y + rect.h,
                                },
                                D2D1_FIGURE_BEGIN_FILLED,
                            );
                            for idx in run {
                                sink.AddLine(point_at(idx, values[idx]));
                            }
                            sink.AddLine(Vector2 {
                                X: end,
                                Y: rect.y + rect.h,
                            });
                            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        }
                        sink.Close()?;
                    }
                    let line = self.factory.CreatePathGeometry()?;
                    let sink = line.Open()?;
                    for run in split_measurements(values, breaks).filter(|r| r.len() >= 2) {
                        sink.BeginFigure(
                            point_at(run.start, values[run.start]),
                            D2D1_FIGURE_BEGIN_HOLLOW,
                        );
                        for idx in run.skip(1) {
                            sink.AddLine(point_at(idx, values[idx]));
                        }
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                    sink.Close()?;
                    Ok(ChartGeometry { key, area, line })
                })()
            };
            *cached = geometry.ok();
        }
        if let Some(chart) = cached {
            self.set_aa_mode(target, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            // SAFETY: paths are closed and target/brush belong to this painter.
            unsafe {
                if !dashed_only && fill.a > 0.0 {
                    brush.SetColor(&fill);
                    target.FillGeometry(&chart.area, brush, None);
                }
                brush.SetColor(&stroke);
                if dashed_only {
                    target.DrawGeometry(&chart.line, brush, 1.4, self.dashed_style.as_ref());
                } else {
                    target.DrawGeometry(&chart.line, brush, 1.6, None);
                }
            }
        }
    }

    pub fn dwrite(&self) -> &IDWriteFactory {
        &self.dwrite
    }

    fn text_layout(
        &self,
        text: &str,
        style: FontStyle,
        width: f32,
        height: f32,
        align: TextAlign,
    ) -> windows_core::Result<IDWriteTextLayout> {
        let mut cache = self.text_layout_cache.borrow_mut();
        cache.lookup.text.clear();
        cache.lookup.text.push_str(text);
        cache.lookup.style = style;
        cache.lookup.width = width.to_bits();
        cache.lookup.height = height.to_bits();
        cache.lookup.align = align;
        cache.lookup.font_scale_pct = self.font_scale_pct;
        if let Some(layout) = cache.get_and_touch() {
            return Ok(layout);
        }
        let fmt = match style {
            FontStyle::Body => &self.fmt_body,
            FontStyle::BodyMedium => &self.fmt_body_med,
            FontStyle::Small => &self.fmt_small,
            FontStyle::SmallMono => &self.fmt_small_mono,
            FontStyle::SmallMonoWrap => &self.fmt_small_mono_wrap,
            FontStyle::KpiValue => &self.fmt_kpi,
            FontStyle::Brand => &self.fmt_brand,
            FontStyle::Mono => &self.fmt_mono,
            FontStyle::Headline => &self.fmt_headline,
            FontStyle::HeroFigure => &self.fmt_hero_figure,
            FontStyle::SubFigure => &self.fmt_sub_figure,
            FontStyle::PaperBrand => &self.fmt_paper_brand,
            FontStyle::PaperEdition => &self.fmt_paper_edition,
            FontStyle::PaperCaption => &self.fmt_paper_caption,
            FontStyle::PaperValue => &self.fmt_paper_value,
            FontStyle::PaperStrong => &self.fmt_paper_strong,
            FontStyle::PaperReading => &self.fmt_paper_reading,
            FontStyle::PaperReadingStrong => &self.fmt_paper_reading_strong,
            FontStyle::FluentTitle => &self.fmt_fluent_title,
            FontStyle::FluentSection => &self.fmt_fluent_section,
            FontStyle::FluentBase => &self.fmt_fluent_base,
            FontStyle::FluentBaseMed => &self.fmt_fluent_base_med,
            FontStyle::FluentBaseSemi => &self.fmt_fluent_base_semi,
            FontStyle::FluentSmall => &self.fmt_fluent_small,
            FontStyle::FluentSmallMed => &self.fmt_fluent_small_med,
            FontStyle::NeutralTitle => &self.fmt_neutral_title,
            FontStyle::NeutralSm => &self.fmt_neutral_sm,
            FontStyle::NeutralSmMed => &self.fmt_neutral_sm_med,
            FontStyle::NeutralSmSemi => &self.fmt_neutral_sm_semi,
        };
        let dwrite_align: DWRITE_TEXT_ALIGNMENT = match align {
            TextAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
            TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            TextAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
        };
        let mut wide = self.utf16_buf.borrow_mut();
        wide.clear();
        wide.extend(text.encode_utf16());
        // SAFETY: wide and fmt outlive creation; alignment belongs to this new layout only.
        let layout = unsafe {
            let layout = self.dwrite.CreateTextLayout(&wide, fmt, width, height)?;
            layout.SetTextAlignment(dwrite_align)?;
            // Apply tracking-tight (-0.025em) before measuring as well as drawing.
            if style == FontStyle::PaperBrand
                && let Ok(brand) = layout.cast::<IDWriteTextLayout1>()
            {
                let range = DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: wide.len() as u32,
                };
                brand.SetPairKerning(true, range)?;
                brand.SetCharacterSpacing(0., -0.025 * fmt.GetFontSize(), 0., range)?;
            }
            layout
        };
        cache.insert(layout.clone());
        Ok(layout)
    }

    /// Measure with the same rounded width, font and wrapping as the inspector.
    pub(crate) fn path_text_height(&self, text: &str, width: f32) -> f32 {
        let Ok(layout) = self.text_layout(
            text,
            FontStyle::SmallMonoWrap,
            width.round(),
            65536.0,
            TextAlign::Left,
        ) else {
            return 20.0;
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: the cached DirectWrite layout is live and metrics is writable.
        if unsafe { layout.GetMetrics(&mut metrics) }.is_ok() {
            metrics.height.ceil().max(16.0)
        } else {
            20.0
        }
    }

    #[inline(never)]
    pub fn measure_text_width(&self, text: &str, style: FontStyle) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let style_id = style as usize;
        if let Some(&w) = self.text_width_cache.borrow()[style_id].get(text) {
            return w;
        }
        let Ok(layout) = self.text_layout(text, style, 4096.0, 64.0, TextAlign::Left) else {
            return 0.0;
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: layout is live and metrics is a writable stack value.
        if unsafe { layout.GetMetrics(&mut metrics) }.is_err() {
            return 0.0;
        }
        let width = metrics.widthIncludingTrailingWhitespace;
        let mut cache = self.text_width_cache.borrow_mut();
        let mut order = self.text_width_order.borrow_mut();
        let total_len: usize = cache.iter().map(HashMap::len).sum();
        if (cache[style_id].len() >= 1024 || total_len >= 4096)
            && let Some(oldest) = order[style_id].pop_front()
        {
            cache[style_id].remove(&oldest);
        }
        let key = text.to_owned();
        if !cache[style_id].contains_key(&key) {
            order[style_id].push_back(key.clone());
        }
        cache[style_id].insert(key, width);
        width
    }

    pub fn hit_test_text_offset(&self, text: &str, style: FontStyle, rel_x: f32) -> usize {
        if text.is_empty() || rel_x <= 0.0 {
            return 0;
        }
        let Ok(layout) = self.text_layout(text, style, 4096.0, 64.0, TextAlign::Left) else {
            return text.len();
        };
        // SAFETY: cached layout is left-aligned; output structs are writable stack values.
        let u16_pos = unsafe {
            let mut is_trailing = BOOL(0);
            let mut is_inside = BOOL(0);
            let mut hit = DWRITE_HIT_TEST_METRICS::default();
            if layout
                .HitTestPoint(rel_x, 8.0, &mut is_trailing, &mut is_inside, &mut hit)
                .is_ok()
            {
                hit.textPosition as usize
                    + if is_trailing.as_bool() {
                        hit.length as usize
                    } else {
                        0
                    }
            } else {
                return text.len();
            }
        };
        let mut seen_u16 = 0usize;
        for (byte_idx, ch) in text.char_indices() {
            if seen_u16 >= u16_pos {
                return byte_idx;
            }
            seen_u16 += ch.len_utf16();
        }
        text.len()
    }

    /// Draws the original Velt application logo (embedded `assets/velt-icon.svg`,
    /// rasterized once) into `rect`, preserving its full color artwork.
    pub fn draw_velt_logo(&mut self, rect: Rect) {
        const KEY: &str = "__velt_original_app_logo_svg__";
        if !self.bitmap_cache.contains_key(KEY) {
            let pixels = crate::brand_icon::velt_logo_pixels();
            let bmp = self.upload_rgba_bitmap(pixels);
            if self.bitmap_cache.len() == 512
                && let Some(oldest) = self.bitmap_order.pop_front()
            {
                self.bitmap_cache.remove(&oldest);
            }
            self.bitmap_order.push_back(KEY.to_owned());
            self.bitmap_cache.insert(KEY.to_owned(), bmp);
        }
        if let (Some(target), Some(Some(bmp))) = (self.active_target(), self.bitmap_cache.get(KEY))
        {
            let dest = rect.to_d2d();
            // SAFETY: bmp belongs to this render target; dest is a finite D2D rect.
            unsafe {
                target.DrawBitmap(
                    bmp,
                    Some(&dest),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
        }
    }

    #[inline(never)]
    pub fn draw_icon(
        &mut self,
        cache_key: &str,
        pixels: Option<&IconPixels>,
        rect: Rect,
        box_bg: D2D1_COLOR_F,
        box_border: D2D1_COLOR_F,
        fallback_fg: D2D1_COLOR_F,
    ) {
        if !cache_key.is_empty() && !self.bitmap_cache.contains_key(cache_key) {
            let bmp = pixels.and_then(|px| self.upload_rgba_bitmap(px));
            if self.bitmap_cache.len() == 512
                && let Some(oldest) = self.bitmap_order.pop_front()
            {
                self.bitmap_cache.remove(&oldest);
            }
            self.bitmap_order.push_back(cache_key.to_owned());
            self.bitmap_cache.insert(cache_key.to_owned(), bmp);
        }

        if let (Some(target), Some(Some(bmp))) =
            (self.active_target(), self.bitmap_cache.get(cache_key))
        {
            let dest = Rect::new(rect.x + 1.0, rect.y + 1.0, rect.w - 2.0, rect.h - 2.0).to_d2d();
            // SAFETY: bmp was created by this render target; dest is a valid D2D rect.
            unsafe {
                target.DrawBitmap(
                    bmp,
                    Some(&dest),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
            return;
        }

        self.draw_vector_icon(
            VectorIcon::Placeholder,
            rect,
            [box_bg, box_border, fallback_fg],
        );
    }

    fn upload_rgba_bitmap(&self, px: &IconPixels) -> Option<ID2D1Bitmap> {
        let target = self.active_target()?;
        let expected = px.width.checked_mul(px.height)?.checked_mul(4)? as usize;
        if px.width == 0 || px.height == 0 || px.rgba.len() < expected {
            return None;
        }
        let mut bgra = self.bgra_buf.borrow_mut();
        bgra.clear();
        bgra.reserve(expected);
        for chunk in px.rgba[..expected].as_chunks::<4>().0 {
            let a = chunk[3] as u16;
            let r = ((chunk[0] as u16 * a + 127) / 255) as u8;
            let g = ((chunk[1] as u16 * a + 127) / 255) as u8;
            let b = ((chunk[2] as u16 * a + 127) / 255) as u8;
            bgra.extend_from_slice(&[b, g, r, chunk[3]]);
        }
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let size = D2D_SIZE_U {
            width: px.width,
            height: px.height,
        };
        // SAFETY: bgra has exact size width*height*4 matching pitch width*4.
        unsafe { target.CreateBitmap(size, Some(bgra.as_ptr().cast()), px.width * 4, &props) }.ok()
    }
}

impl VectorCanvas<'_> {
    fn draw_icon(&self, icon: VectorIcon, rect: Rect, colors: [D2D1_COLOR_F; 3]) {
        match icon {
            VectorIcon::Sidebar(icon) => self.draw_sidebar_icon(icon, rect, colors[0]),
            VectorIcon::Glyph(glyph) => self.draw_ui_glyph(glyph, rect, colors[0]),
            VectorIcon::Placeholder => self.draw_placeholder(rect, colors),
        }
    }

    fn draw_placeholder(&self, rect: Rect, colors: [D2D1_COLOR_F; 3]) {
        let [box_bg, box_border, fallback_fg] = colors;
        self.fill_rounded_rect(rect, 5.0, &box_bg);
        self.stroke_rounded_rect(rect, 5.0, 1.0, &box_border);
        let inner = Rect::new(rect.x + 4.5, rect.y + 4.5, rect.w - 9.0, rect.h - 9.0);
        self.stroke_rounded_rect(inner, 2.0, 1.2, &fallback_fg);
        self.fill_circle(
            rect.x + rect.w * 0.5,
            rect.y + rect.h * 0.5,
            1.5,
            &fallback_fg,
        );
    }
    fn fill_rounded_rect(&self, rect: Rect, radius: f32, color: &D2D1_COLOR_F) {
        let target = self.target;
        let brush = self.brush;
        let rr = D2D1_ROUNDED_RECT {
            rect: rect.to_d2d(),
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: target and brush are live; rr contains finite UI coordinates.
        unsafe {
            brush.SetColor(color);
            target.FillRoundedRectangle(&rr, brush);
        }
    }

    fn stroke_rounded_rect(&self, rect: Rect, radius: f32, width: f32, color: &D2D1_COLOR_F) {
        let target = self.target;
        let brush = self.brush;
        let rr = D2D1_ROUNDED_RECT {
            rect: rect.to_d2d(),
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: target and brush are live; rr contains finite UI coordinates.
        unsafe {
            brush.SetColor(color);
            target.DrawRoundedRectangle(&rr, brush, width, None);
        }
    }

    fn fill_circle(&self, cx: f32, cy: f32, r: f32, color: &D2D1_COLOR_F) {
        let target = self.target;
        let brush = self.brush;
        let ellipse = D2D1_ELLIPSE {
            point: Vector2 { X: cx, Y: cy },
            radiusX: r,
            radiusY: r,
        };
        // SAFETY: target and brush are live; ellipse contains UI coordinates.
        unsafe {
            brush.SetColor(color);
            target.FillEllipse(&ellipse, brush);
        }
    }

    fn stroke_circle(&self, cx: f32, cy: f32, r: f32, width: f32, color: &D2D1_COLOR_F) {
        let target = self.target;
        let brush = self.brush;
        let ellipse = D2D1_ELLIPSE {
            point: Vector2 { X: cx, Y: cy },
            radiusX: r,
            radiusY: r,
        };
        // SAFETY: target and brush are live; ellipse contains UI coordinates.
        unsafe {
            brush.SetColor(color);
            target.DrawEllipse(&ellipse, brush, width, self.round_style);
        }
    }

    fn draw_round_line(&self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: D2D1_COLOR_F) {
        let target = self.target;
        let brush = self.brush;
        // SAFETY: target, brush, and optional round_style are live resources from the same factory.
        unsafe {
            brush.SetColor(&color);
            target.DrawLine(
                Vector2 { X: x0, Y: y0 },
                Vector2 { X: x1, Y: y1 },
                brush,
                width,
                self.round_style,
            );
        }
    }

    fn draw_round_polyline(&self, pts: &[(f32, f32)], width: f32, color: D2D1_COLOR_F) {
        if pts.len() < 2 {
            return;
        }
        let target = self.target;
        let brush = self.brush;
        // SAFETY: target, brush, and optional round_style are live resources from the same factory.
        unsafe {
            brush.SetColor(&color);
            for win in pts.windows(2) {
                target.DrawLine(
                    Vector2 {
                        X: win[0].0,
                        Y: win[0].1,
                    },
                    Vector2 {
                        X: win[1].0,
                        Y: win[1].1,
                    },
                    brush,
                    width,
                    self.round_style,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_arc(
        &self,
        ox: f32,
        oy: f32,
        s: f32,
        cx: f32,
        cy: f32,
        r: f32,
        start: f32,
        end: f32,
        steps: usize,
        stroke: f32,
        color: D2D1_COLOR_F,
    ) {
        let mut pts = [(0.0_f32, 0.0_f32); 17];
        let count = (steps + 1).min(pts.len());
        let denom = (count - 1).max(1) as f32;
        for (i, pt) in pts.iter_mut().take(count).enumerate() {
            let a = start + (end - start) * (i as f32 / denom);
            let (sa, ca) = a.sin_cos();
            *pt = (ox + (cx + ca * r) * s, oy + (cy + sa * r) * s);
        }
        self.draw_round_polyline(&pts[..count], stroke, color);
    }

    /// Compact bytecode interpreter for 16x16 vector icons (coords in tenths, radii in twentieths).
    #[inline(never)]
    fn draw_icon_ops(&self, rect: Rect, color: D2D1_COLOR_F, stroke_cfg: (f32, f32), ops: &[u8]) {
        const OP_LINE: u8 = 1;
        const OP_POLY: u8 = 2;
        const OP_RRECT: u8 = 3;
        const OP_SCIRCLE: u8 = 4;
        const OP_FCIRCLE: u8 = 5;

        let side = rect.w.min(rect.h).max(1.0);
        let s = side / 16.0;
        let ox = rect.x + (rect.w - side) * 0.5;
        let oy = rect.y + (rect.h - side) * 0.5;
        let stroke = (stroke_cfg.0 * s).max(stroke_cfg.1);
        let px = |v: u8| ox + (v as f32 * 0.1) * s;
        let py = |v: u8| oy + (v as f32 * 0.1) * s;
        let sw = |pct: u8| stroke * (pct as f32 * 0.01);

        let mut i = 0;
        let mut pts = [(0.0_f32, 0.0_f32); 16];
        while i < ops.len() {
            match ops[i] {
                OP_LINE => {
                    self.draw_round_line(
                        px(ops[i + 2]),
                        py(ops[i + 3]),
                        px(ops[i + 4]),
                        py(ops[i + 5]),
                        sw(ops[i + 1]),
                        color,
                    );
                    i += 6;
                }
                OP_POLY => {
                    let w = sw(ops[i + 1]);
                    let n = (ops[i + 2] as usize).min(pts.len());
                    for (k, pt) in pts.iter_mut().take(n).enumerate() {
                        *pt = (px(ops[i + 3 + k * 2]), py(ops[i + 4 + k * 2]));
                    }
                    self.draw_round_polyline(&pts[..n], w, color);
                    i += 3 + n * 2;
                }
                OP_RRECT => {
                    self.stroke_rounded_rect(
                        Rect::new(
                            px(ops[i + 2]),
                            py(ops[i + 3]),
                            (ops[i + 4] as f32 * 0.1) * s,
                            (ops[i + 5] as f32 * 0.1) * s,
                        ),
                        (ops[i + 6] as f32 * 0.1) * s,
                        sw(ops[i + 1]),
                        &color,
                    );
                    i += 7;
                }
                OP_SCIRCLE => {
                    self.stroke_circle(
                        px(ops[i + 2]),
                        py(ops[i + 3]),
                        (ops[i + 4] as f32 * 0.05) * s,
                        sw(ops[i + 1]),
                        &color,
                    );
                    i += 5;
                }
                OP_FCIRCLE => {
                    self.fill_circle(
                        px(ops[i + 1]),
                        py(ops[i + 2]),
                        (ops[i + 3] as f32 * 0.05) * s,
                        &color,
                    );
                    i += 4;
                }
                _ => break,
            }
        }
    }

    fn stroke_d2d_path(
        &self,
        stroke: f32,
        color: D2D1_COLOR_F,
        build: impl FnOnce(&ID2D1GeometrySink),
    ) {
        // SAFETY: factory, target, brush, and round_style are live Direct2D resources on the UI thread.
        unsafe {
            let Ok(path) = self.factory.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = path.Open() else {
                return;
            };
            build(&sink);
            if sink.Close().is_err() {
                return;
            }
            self.brush.SetColor(&color);
            self.target
                .DrawGeometry(&path, self.brush, stroke, self.round_style);
        }
    }

    fn draw_sidebar_icon(&self, icon: SidebarIcon, rect: Rect, color: D2D1_COLOR_F) {
        // Exact Lucide 24x24 viewBox scaled to 15x15 DIP at 100% scale (stroke 1.25 DIP).
        let side = (rect.w.min(rect.h).max(1.0)) * (15.0 / 16.0);
        let s = side / 24.0;
        let ox = rect.x + (rect.w - side) * 0.5;
        let oy = rect.y + (rect.h - side) * 0.5;
        let stroke = (2.0 * s).max(1.0);
        let pt = |x: f32, y: f32| Vector2 {
            X: ox + x * s,
            Y: oy + y * s,
        };
        let arc_seg = |x: f32, y: f32, r: f32, large: bool, cw: bool| D2D1_ARC_SEGMENT {
            point: pt(x, y),
            size: D2D_SIZE_F {
                width: r * s,
                height: r * s,
            },
            rotationAngle: 0.0,
            sweepDirection: if cw {
                D2D1_SWEEP_DIRECTION_CLOCKWISE
            } else {
                D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
            },
            arcSize: if large {
                D2D1_ARC_SIZE_LARGE
            } else {
                D2D1_ARC_SIZE_SMALL
            },
        };

        match icon {
            SidebarIcon::Processes => {
                // Lucide LayoutGrid: 4 hollow rounded squares (3,3), (14,3), (14,14), (3,14), 7x7, rx=1
                for (rx, ry) in [(3.0, 3.0), (14.0, 3.0), (14.0, 14.0), (3.0, 14.0)] {
                    self.stroke_rounded_rect(
                        Rect::new(ox + rx * s, oy + ry * s, 7.0 * s, 7.0 * s),
                        1.0 * s,
                        stroke,
                        &color,
                    );
                }
            }
            SidebarIcon::Performance => {
                // Lucide Activity: M22 12h-2.48a2 2 0 0 0-1.93 1.46l-2.35 8.36a.25.25 0 0 1-.48 0L9.24 2.18a.25.25 0 0 0-.48 0l-2.35 8.36A2 2 0 0 1 4.49 12H2
                self.stroke_d2d_path(stroke, color, |sink| {
                    // SAFETY: `sink` is a valid open `ID2D1GeometrySink` provided by `stroke_d2d_path`.
                    unsafe {
                        sink.BeginFigure(pt(22.0, 12.0), D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddLine(pt(19.52, 12.0));
                        sink.AddArc(&arc_seg(17.59, 13.46, 2.0, false, false));
                        sink.AddLine(pt(15.24, 21.82));
                        sink.AddArc(&arc_seg(14.76, 21.82, 0.25, false, true));
                        sink.AddLine(pt(9.24, 2.18));
                        sink.AddArc(&arc_seg(8.76, 2.18, 0.25, false, false));
                        sink.AddLine(pt(6.41, 10.54));
                        sink.AddArc(&arc_seg(4.49, 12.0, 2.0, false, true));
                        sink.AddLine(pt(2.0, 12.0));
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                });
            }
            SidebarIcon::Startup => {
                // Lucide Power: M12 2v10 + M18.4 6.6a9 9 0 1 1-12.77.04
                self.stroke_d2d_path(stroke, color, |sink| {
                    // SAFETY: `sink` is a valid open `ID2D1GeometrySink` provided by `stroke_d2d_path`.
                    unsafe {
                        sink.BeginFigure(pt(12.0, 2.0), D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddLine(pt(12.0, 12.0));
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);

                        sink.BeginFigure(pt(18.4, 6.6), D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddArc(&arc_seg(5.63, 6.64, 9.0, true, true));
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                });
            }
            SidebarIcon::Users => {
                // Lucide Users: circle(9,7,r=4) + shoulder + secondary user arcs
                self.stroke_circle(ox + 9.0 * s, oy + 7.0 * s, 4.0 * s, stroke, &color);
                self.stroke_d2d_path(stroke, color, |sink| {
                    // SAFETY: `sink` is a valid open `ID2D1GeometrySink` provided by `stroke_d2d_path`.
                    unsafe {
                        // M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2
                        sink.BeginFigure(pt(16.0, 21.0), D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddLine(pt(16.0, 19.0));
                        sink.AddArc(&arc_seg(12.0, 15.0, 4.0, false, false));
                        sink.AddLine(pt(6.0, 15.0));
                        sink.AddArc(&arc_seg(2.0, 19.0, 4.0, false, false));
                        sink.AddLine(pt(2.0, 21.0));
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);

                        // M16 3.13a4 4 0 0 1 0 7.75
                        sink.BeginFigure(pt(16.0, 3.13), D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddArc(&arc_seg(16.0, 10.88, 4.0, false, true));
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);

                        // M22 21v-2a4 4 0 0 0-3-3.87
                        sink.BeginFigure(pt(22.0, 21.0), D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddLine(pt(22.0, 19.0));
                        sink.AddArc(&arc_seg(19.0, 15.13, 4.0, false, false));
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                });
            }
            SidebarIcon::Services => {
                // Lucide Sliders: 3 vertical sliders with horizontal knobs
                self.stroke_d2d_path(stroke, color, |sink| {
                    // SAFETY: `sink` is a valid open `ID2D1GeometrySink` provided by `stroke_d2d_path`.
                    unsafe {
                        for (x0, y0, x1, y1) in [
                            (4.0, 21.0, 4.0, 14.0),
                            (4.0, 10.0, 4.0, 3.0),
                            (2.0, 14.0, 6.0, 14.0),
                            (12.0, 21.0, 12.0, 12.0),
                            (12.0, 8.0, 12.0, 3.0),
                            (10.0, 8.0, 14.0, 8.0),
                            (20.0, 21.0, 20.0, 16.0),
                            (20.0, 12.0, 20.0, 3.0),
                            (18.0, 16.0, 22.0, 16.0),
                        ] {
                            sink.BeginFigure(pt(x0, y0), D2D1_FIGURE_BEGIN_HOLLOW);
                            sink.AddLine(pt(x1, y1));
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                    }
                });
            }
            SidebarIcon::Hunter => {
                // Lucide Radar: outer/inner open arcs + dots + center hollow circle + scan line
                self.stroke_circle(ox + 12.0 * s, oy + 12.0 * s, 2.0 * s, stroke, &color);
                self.stroke_d2d_path(stroke, color, |sink| {
                    // SAFETY: `sink` is a valid open `ID2D1GeometrySink` provided by `stroke_d2d_path`.
                    unsafe {
                        // M19.07 4.93A10 10 0 0 0 6.99 3.34
                        sink.BeginFigure(pt(19.07, 4.93), D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddArc(&arc_seg(6.99, 3.34, 10.0, false, false));
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);

                        // M2.29 9.62A10 10 0 1 0 21.31 8.35
                        sink.BeginFigure(pt(2.29, 9.62), D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddArc(&arc_seg(21.31, 8.35, 10.0, true, false));
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);

                        // M16.24 7.76A6 6 0 1 0 8.23 16.67
                        sink.BeginFigure(pt(16.24, 7.76), D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddArc(&arc_seg(8.23, 16.67, 6.0, true, false));
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);

                        // M17.99 11.66A6 6 0 0 1 15.77 16.67
                        sink.BeginFigure(pt(17.99, 11.66), D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddArc(&arc_seg(15.77, 16.67, 6.0, false, true));
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);

                        // m13.41 10.59 5.66-5.66
                        sink.BeginFigure(pt(13.41, 10.59), D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddLine(pt(19.07, 4.93));
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);

                        // M4 6h.01 & M12 18h.01
                        sink.BeginFigure(pt(4.0, 6.0), D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddLine(pt(4.01, 6.0));
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);

                        sink.BeginFigure(pt(12.0, 18.0), D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddLine(pt(12.01, 18.0));
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                });
            }
            SidebarIcon::MemoryCleaner => {
                // Lucide Cpu: outer rect(4,4,16,16,rx=2) + inner rect(9,9,6,6,rx=1) + 8 pins
                self.stroke_rounded_rect(
                    Rect::new(ox + 4.0 * s, oy + 4.0 * s, 16.0 * s, 16.0 * s),
                    2.0 * s,
                    stroke,
                    &color,
                );
                self.stroke_rounded_rect(
                    Rect::new(ox + 9.0 * s, oy + 9.0 * s, 6.0 * s, 6.0 * s),
                    1.0 * s,
                    stroke,
                    &color,
                );
                self.stroke_d2d_path(stroke, color, |sink| {
                    // SAFETY: `sink` is a valid open `ID2D1GeometrySink` provided by `stroke_d2d_path`.
                    unsafe {
                        for (x0, y0, x1, y1) in [
                            (9.0, 2.0, 9.0, 4.0),
                            (15.0, 2.0, 15.0, 4.0),
                            (9.0, 20.0, 9.0, 22.0),
                            (15.0, 20.0, 15.0, 22.0),
                            (2.0, 9.0, 4.0, 9.0),
                            (2.0, 15.0, 4.0, 15.0),
                            (20.0, 9.0, 22.0, 9.0),
                            (20.0, 15.0, 22.0, 15.0),
                        ] {
                            sink.BeginFigure(pt(x0, y0), D2D1_FIGURE_BEGIN_HOLLOW);
                            sink.AddLine(pt(x1, y1));
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                    }
                });
            }
            SidebarIcon::Kernel => {
                // Activity / kernel pulse trace.
                self.stroke_d2d_path(stroke, color, |sink| {
                    // SAFETY: `sink` is a valid open `ID2D1GeometrySink` provided by `stroke_d2d_path`.
                    unsafe {
                        for (x0, y0, x1, y1) in [
                            (2.0, 12.0, 6.5, 12.0),
                            (6.5, 12.0, 9.0, 6.0),
                            (9.0, 6.0, 13.0, 18.0),
                            (13.0, 18.0, 15.5, 10.0),
                            (15.5, 10.0, 18.0, 12.0),
                            (18.0, 12.0, 22.0, 12.0),
                        ] {
                            sink.BeginFigure(pt(x0, y0), D2D1_FIGURE_BEGIN_HOLLOW);
                            sink.AddLine(pt(x1, y1));
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                    }
                });
            }
            SidebarIcon::Settings => {
                // Lucide Settings: smooth 6-tooth hollow gear + center hollow circle(12,12,r=3)
                self.stroke_circle(ox + 12.0 * s, oy + 12.0 * s, 3.0 * s, stroke, &color);
                self.stroke_d2d_path(stroke, color, |sink| {
                    // SAFETY: `sink` is a valid open `ID2D1GeometrySink` provided by `stroke_d2d_path`.
                    unsafe {
                        sink.BeginFigure(pt(12.22, 2.00), D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddLine(pt(11.78, 2.00));
                        sink.AddArc(&arc_seg(9.78, 4.00, 2.0, false, false));
                        sink.AddLine(pt(9.78, 4.18));
                        sink.AddArc(&arc_seg(8.78, 5.91, 2.0, false, true));
                        sink.AddLine(pt(8.35, 6.16));
                        sink.AddArc(&arc_seg(6.35, 6.16, 2.0, false, true));
                        sink.AddLine(pt(6.20, 6.08));
                        sink.AddArc(&arc_seg(3.47, 6.81, 2.0, false, false));
                        sink.AddLine(pt(3.25, 7.19));
                        sink.AddArc(&arc_seg(3.98, 9.92, 2.0, false, false));
                        sink.AddLine(pt(4.13, 10.02));
                        sink.AddArc(&arc_seg(5.13, 11.74, 2.0, false, true));
                        sink.AddLine(pt(5.13, 12.25));
                        sink.AddArc(&arc_seg(4.13, 13.99, 2.0, false, true));
                        sink.AddLine(pt(3.98, 14.08));
                        sink.AddArc(&arc_seg(3.25, 16.81, 2.0, false, false));
                        sink.AddLine(pt(3.47, 17.19));
                        sink.AddArc(&arc_seg(6.20, 17.92, 2.0, false, false));
                        sink.AddLine(pt(6.35, 17.84));
                        sink.AddArc(&arc_seg(8.35, 17.84, 2.0, false, true));
                        sink.AddLine(pt(8.78, 18.09));
                        sink.AddArc(&arc_seg(9.78, 19.82, 2.0, false, true));
                        sink.AddLine(pt(9.78, 20.00));
                        sink.AddArc(&arc_seg(11.78, 22.00, 2.0, false, false));
                        sink.AddLine(pt(12.22, 22.00));
                        sink.AddArc(&arc_seg(14.22, 20.00, 2.0, false, false));
                        sink.AddLine(pt(14.22, 19.82));
                        sink.AddArc(&arc_seg(15.22, 18.09, 2.0, false, true));
                        sink.AddLine(pt(15.65, 17.84));
                        sink.AddArc(&arc_seg(17.65, 17.84, 2.0, false, true));
                        sink.AddLine(pt(17.80, 17.92));
                        sink.AddArc(&arc_seg(20.53, 17.19, 2.0, false, false));
                        sink.AddLine(pt(20.75, 16.80));
                        sink.AddArc(&arc_seg(20.02, 14.07, 2.0, false, false));
                        sink.AddLine(pt(19.87, 13.99));
                        sink.AddArc(&arc_seg(18.87, 12.25, 2.0, false, true));
                        sink.AddLine(pt(18.87, 11.75));
                        sink.AddArc(&arc_seg(19.87, 10.01, 2.0, false, true));
                        sink.AddLine(pt(20.02, 9.92));
                        sink.AddArc(&arc_seg(20.75, 7.19, 2.0, false, false));
                        sink.AddLine(pt(20.53, 6.81));
                        sink.AddArc(&arc_seg(17.80, 6.08, 2.0, false, false));
                        sink.AddLine(pt(17.65, 6.16));
                        sink.AddArc(&arc_seg(15.65, 6.16, 2.0, false, true));
                        sink.AddLine(pt(15.22, 5.91));
                        sink.AddArc(&arc_seg(14.22, 4.18, 2.0, false, true));
                        sink.AddLine(pt(14.22, 4.00));
                        sink.AddArc(&arc_seg(12.22, 2.00, 2.0, false, false));
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    }
                });
            }
        }
    }

    fn draw_ui_glyph(&self, glyph: UiGlyph, rect: Rect, color: D2D1_COLOR_F) {
        const L: u8 = 1;
        const P: u8 = 2;
        const R: u8 = 3;
        const C: u8 = 4;
        const F: u8 = 5;

        const OPS_EYE: &[u8] = &[
            P, 100, 5, 16, 80, 42, 48, 80, 38, 118, 48, 144, 80, P, 100, 5, 16, 80, 42, 112, 80,
            122, 118, 112, 144, 80, C, 100, 80, 80, 42,
        ];
        const OPS_WARNING: &[u8] = &[
            P, 100, 4, 80, 22, 142, 132, 18, 132, 80, 22, L, 100, 80, 62, 80, 96, F, 80, 115, 17,
        ];
        const OPS_LEAF: &[u8] = &[
            P, 100, 7, 30, 130, 36, 76, 68, 42, 132, 28, 120, 92, 86, 122, 30, 130, L, 90, 30, 130,
            96, 64,
        ];
        const OPS_SHIELD_CHECK: &[u8] = &[
            P, 100, 7, 80, 18, 132, 40, 126, 94, 80, 140, 34, 94, 28, 40, 80, 18, P, 100, 3, 54,
            80, 73, 99, 108, 60,
        ];
        const OPS_STOP: &[u8] = &[R, 100, 32, 32, 96, 96, 16];
        const OPS_PLAY: &[u8] = &[P, 100, 4, 45, 30, 128, 80, 45, 130, 45, 30];
        const OPS_RESTART: &[u8] = &[P, 100, 3, 104, 24, 128, 48, 96, 58];
        const OPS_FOLDER: &[u8] = &[
            P, 100, 7, 20, 42, 62, 42, 76, 58, 140, 58, 140, 126, 20, 126, 20, 42,
        ];
        const OPS_PAUSE: &[u8] = &[R, 100, 40, 30, 28, 100, 8, R, 100, 92, 30, 28, 100, 8];
        const OPS_COPY: &[u8] = &[
            R, 100, 54, 54, 82, 82, 14, P, 100, 5, 48, 104, 26, 104, 26, 26, 104, 26, 104, 48,
        ];
        const OPS_ZOOM_OUT: &[u8] = &[
            C, 100, 72, 72, 88, L, 110, 105, 105, 138, 138, L, 95, 52, 72, 92, 72,
        ];
        const OPS_ZOOM_IN: &[u8] = &[
            C, 100, 72, 72, 88, L, 110, 105, 105, 138, 138, L, 95, 52, 72, 92, 72, L, 95, 72, 52,
            72, 92,
        ];
        const OPS_SCISSORS: &[u8] = &[
            C, 95, 42, 46, 36, C, 95, 42, 114, 36, L, 95, 56, 56, 134, 122, L, 95, 56, 104, 134, 38,
        ];
        const OPS_ACTIVITY: &[u8] = &[P, 100, 6, 18, 82, 46, 82, 64, 34, 92, 126, 112, 82, 142, 82];
        const OPS_TASKBAR: &[u8] = &[
            R, 100, 20, 28, 120, 104, 16, L, 100, 20, 100, 140, 100, L, 100, 44, 116, 57, 116, L,
            100, 73, 116, 86, 116, L, 100, 102, 116, 115, 116,
        ];
        const OPS_KEYBOARD: &[u8] = &[
            R, 100, 17, 37, 126, 86, 14, F, 44, 62, 12, F, 68, 62, 12, F, 92, 62, 12, F, 116, 62,
            12, F, 44, 85, 12, F, 68, 85, 12, F, 92, 85, 12, F, 116, 85, 12, L, 100, 57, 107, 103,
            107,
        ];

        let ops = match glyph {
            UiGlyph::Eye => OPS_EYE,
            UiGlyph::Warning => OPS_WARNING,
            UiGlyph::Leaf => OPS_LEAF,
            UiGlyph::ShieldCheck => OPS_SHIELD_CHECK,
            UiGlyph::Stop => OPS_STOP,
            UiGlyph::Play => OPS_PLAY,
            UiGlyph::Restart => OPS_RESTART,
            UiGlyph::Folder => OPS_FOLDER,
            UiGlyph::Pause => OPS_PAUSE,
            UiGlyph::Copy => OPS_COPY,
            UiGlyph::ZoomIn => OPS_ZOOM_IN,
            UiGlyph::ZoomOut => OPS_ZOOM_OUT,
            UiGlyph::Scissors => OPS_SCISSORS,
            UiGlyph::Activity => OPS_ACTIVITY,
            UiGlyph::Taskbar => OPS_TASKBAR,
            UiGlyph::Keyboard => OPS_KEYBOARD,
        };
        self.draw_icon_ops(rect, color, (1.35, 1.05), ops);

        if matches!(glyph, UiGlyph::Restart) {
            let side = rect.w.min(rect.h).max(1.0);
            let s = side / 16.0;
            let ox = rect.x + (rect.w - side) * 0.5;
            let oy = rect.y + (rect.h - side) * 0.5;
            let stroke = (1.35 * s).max(1.05);
            self.draw_arc(
                ox,
                oy,
                s,
                8.0,
                8.0,
                4.8,
                -0.35,
                std::f32::consts::TAU - 1.15,
                12,
                stroke,
                color,
            );
        }
    }
}

#[cfg(test)]
#[path = "painter_tests.rs"]
mod tests;
