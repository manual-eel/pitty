use gpui::{
    App, Bounds, Element, ElementId, Entity, GlobalElementId, Hsla, InspectorElementId,
    IntoElement, LayoutId, PaintQuad, Pixels, Point, ShapedLine, Style, Window, fill, font,
    outline, point, px, relative, size,
};

use alacritty_terminal::vte::ansi::CursorShape;

use crate::{
    config::Config,
    terminal_view::{CellMetrics, TerminalView},
};

const LINE_HEIGHT_FACTOR: f32 = 1.3;
pub const PADDING: f32 = 8.0;

pub struct TerminalElement {
    view: Entity<TerminalView>,
    focused: bool,
}

impl TerminalElement {
    pub fn new(view: Entity<TerminalView>, focused: bool) -> Self {
        Self { view, focused }
    }
}

pub struct PrepaintState {
    background: Hsla,
    origin: Point<Pixels>,
    line_height: Pixels,
    lines: Vec<ShapedLine>,
    quads: Vec<PaintQuad>,
    cursor: Option<PaintQuad>,
}

impl IntoElement for TerminalElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TerminalElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let config = cx.global::<Config>();
        let base_font = font(config.font.family.clone());
        let font_size: f32 = config.font.size.into();
        let font_size_px = px(font_size);
        let text_system = window.text_system().clone();
        let font_id = text_system.resolve_font(&base_font);
        let metrics = CellMetrics {
            width: text_system
                .advance(font_id, font_size_px, 'M')
                .map(|advance| advance.width)
                .unwrap_or(px(font_size * 0.6)),
            height: (font_size_px * LINE_HEIGHT_FACTOR).round(),
        };

        let padding = px(PADDING);
        let origin = bounds.origin + point(padding, padding);
        let content_size = bounds.size - size(padding * 2.0, padding * 2.0);
        let columns = (content_size.width / metrics.width).floor().max(2.0) as u16;
        let lines = (content_size.height / metrics.height).floor().max(1.0) as u16;

        let frame = self.view.update(cx, |view, _| {
            view.set_bounds(bounds);
            view.resize(columns, lines, metrics);
            view.frame(&base_font)
        });

        let cell_bounds = |column: usize, line: usize, width: usize| {
            Bounds::new(
                origin + point(metrics.width * column as f32, metrics.height * line as f32),
                size(metrics.width * width as f32, metrics.height),
            )
        };

        let mut quads = Vec::new();
        let mut shaped = Vec::with_capacity(frame.rows.len());
        for (line, row) in frame.rows.into_iter().enumerate() {
            quads.extend(
                row.backgrounds
                    .iter()
                    .map(|span| fill(cell_bounds(span.column, line, span.width), span.color)),
            );
            shaped.push(text_system.shape_line(
                row.text,
                font_size_px,
                &row.runs,
                Some(metrics.width),
            ));
        }

        let cursor = frame.cursor.map(|cursor| {
            let bounds = cell_bounds(cursor.column, cursor.line, 1);
            let thickness = (metrics.width / 8.).max(px(2.)).min(metrics.width);
            match cursor.shape {
                CursorShape::Beam => fill(
                    Bounds::new(bounds.origin, size(thickness, bounds.size.height)),
                    frame.cursor_color,
                ),
                CursorShape::Underline => fill(
                    Bounds::new(
                        point(bounds.left(), bounds.bottom() - thickness),
                        size(bounds.size.width, thickness),
                    ),
                    frame.cursor_color,
                ),
                CursorShape::Block if self.focused => fill(bounds, frame.cursor_color.opacity(0.7)),
                _ => outline(bounds, frame.cursor_color, gpui::BorderStyle::Solid),
            }
        });

        PrepaintState {
            background: frame.background,
            origin,
            line_height: metrics.height,
            lines: shaped,
            quads,
            cursor,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            window.paint_quad(fill(bounds, prepaint.background));
            for quad in prepaint.quads.drain(..) {
                window.paint_quad(quad);
            }
            for (line, shaped) in prepaint.lines.iter().enumerate() {
                let origin = prepaint.origin + point(px(0.), prepaint.line_height * line as f32);
                let _ = shaped.paint(origin, prepaint.line_height, window, cx);
            }
            if let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
        });
    }
}
