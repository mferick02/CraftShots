//! The “Gallery” tab: every screenshot in a grid, by month.

use std::ops::Range;

use craftshots_core::Screenshot;
use eframe::egui;
use egui::epaint::RectShape;
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Rect, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
    pos2, vec2,
};

use crate::common::{number, screenshots as count_text};
use super::images::{Images, State};
use super::instances::Instances;
use super::style::{self, MARGIN, icon};

const MIN_WIDTH: f32 = 230.0;
const GAP: f32 = 10.0;
const TITLE_HEIGHT: f32 = 56.0;
const RADIUS: CornerRadius = CornerRadius::same(8);

#[derive(Default)]
pub struct Gallery {
    /// Screenshot that must be in view: the last one the viewer showed.
    pub show: Option<usize>,
    /// What it shows is something else: it starts again from the top.
    top: bool,
    offset: f32,
}

#[derive(Debug, PartialEq)]
enum Content {
    /// Title of a month and how many screenshots it has.
    Month(usize, usize),
    Shots(Range<usize>),
}

#[derive(Debug, PartialEq)]
struct Row {
    y: f32,
    height: f32,
    content: Content,
}

impl Gallery {
    /// The next time it is drawn it starts from the top.
    pub fn go_to_top(&mut self) {
        self.top = true;
    }

    /// Draws the grid. Returns the screenshot that was clicked.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        screenshots: &[Screenshot],
        instances: &Instances,
        images: &mut Images,
    ) -> Option<usize> {
        let width = ui.available_width() - MARGIN * 2.0;
        let columns = (((width + GAP) / (MIN_WIDTH + GAP)) as usize).max(1);
        let side = ((width - GAP * (columns - 1) as f32) / columns as f32).floor();
        let size = vec2(side, (side * 9.0 / 16.0).round());
        let (rows, total_height) = rows(screenshots, columns, size.y);

        let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if std::mem::take(&mut self.top) {
            area = area.vertical_scroll_offset(0.0);
        }
        if let Some(i) = self.show.take() {
            let visible_height = ui.available_height();
            if let Some(y) = scroll_to(&rows, i, self.offset, visible_height) {
                area = area.vertical_scroll_offset(y);
            }
        }
        let mut clicked_item = None;
        let output = area.show_viewport(ui, |ui, view| {
            ui.set_height(total_height);
            let origin = ui.max_rect().min + vec2(MARGIN, 0.0);
            let visible = rows.iter().filter(|f| f.y < view.max.y && f.y + f.height > view.min.y);
            for row in visible {
                let corner = origin + vec2(0.0, row.y);
                match &row.content {
                    Content::Month(first, total) => {
                        title(ui, corner, row.height, &screenshots[*first].month_title(), *total);
                    }
                    Content::Shots(range) => {
                        for (column, i) in range.clone().enumerate() {
                            let x = column as f32 * (size.x + GAP);
                            let rect = Rect::from_min_size(corner + vec2(x, 0.0), size);
                            let instance = instances.of(&screenshots[i]).map(|instance| instance.name.as_str());
                            if picture(ui, rect, &screenshots[i], instance, images) {
                                clicked_item = Some(i);
                            }
                        }
                    }
                }
            }
        });
        self.offset = output.state.clamped_offset().y;
        clicked_item
    }
}

/// Lays the screenshots out in rows, with a title where each month starts.
fn rows(screenshots: &[Screenshot], columns: usize, shot_height: f32) -> (Vec<Row>, f32) {
    let mut rows = Vec::new();
    let mut y = 0.0;
    let mut start = 0;
    for group in screenshots.chunk_by(|a, b| a.month() == b.month()) {
        rows.push(Row { y, height: TITLE_HEIGHT, content: Content::Month(start, group.len()) });
        y += TITLE_HEIGHT;
        let end = start + group.len();
        while start < end {
            let to = (start + columns).min(end);
            rows.push(Row { y, height: shot_height, content: Content::Shots(start..to) });
            y += shot_height + GAP;
            start = to;
        }
    }
    (rows, y + MARGIN)
}

/// Where to scroll so that screenshot `i` is visible, or `None` if it already is.
fn scroll_to(rows: &[Row], i: usize, current: f32, visible_height: f32) -> Option<f32> {
    let row = rows.iter().find(|f| matches!(&f.content, Content::Shots(r) if r.contains(&i)))?;
    let is_visible = row.y >= current && row.y + row.height <= current + visible_height;
    (!is_visible).then(|| (row.y - (visible_height - row.height) / 2.0).max(0.0))
}

fn title(ui: &Ui, corner: egui::Pos2, height: f32, month: &str, total: usize) {
    let base = corner + vec2(0.0, height - 14.0);
    let written = ui.painter().text(
        base,
        Align2::LEFT_BOTTOM,
        month,
        style::bold_font(17.0),
        ui.visuals().text_color(),
    );
    ui.painter().text(
        pos2(written.right() + 10.0, base.y - 1.0),
        Align2::LEFT_BOTTOM,
        number(total),
        FontId::proportional(13.5),
        ui.visuals().weak_text_color(),
    );
}

/// A thumbnail: under the pointer it says when it was taken and, if it is known, in which instance.
/// Returns whether it was clicked.
fn picture(ui: &mut Ui, rect: Rect, screenshot: &Screenshot, instance: Option<&str>, images: &mut Images) -> bool {
    let response = ui.interact(rect, ui.scope_id().with(&screenshot.path), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &screenshot.name));
    let background = ui.visuals().widgets.inactive.bg_fill;
    let dim = ui.visuals().weak_text_color();
    match images.thumbnail(screenshot) {
        State::Ready(texture) => {
            let everything = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().add(RectShape::filled(rect, RADIUS, Color32::WHITE).with_texture(texture.id(), everything));
        }
        State::Loading => {
            ui.painter().rect_filled(rect, RADIUS, background);
        }
        State::Broken => {
            ui.painter().rect_filled(rect, RADIUS, background);
            let center = rect.center();
            ui.painter().text(center, Align2::CENTER_CENTER, icon::WARNING, style::icon_font(22.0), dim);
        }
    }
    if response.hovered() || response.has_focus() {
        let foot = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 30.0), rect.max);
        let corners = CornerRadius { nw: 0, ne: 0, sw: RADIUS.sw, se: RADIUS.se };
        ui.painter().rect_filled(foot, corners, Color32::from_black_alpha(165));
        let date = ui.painter().text(
            foot.left_center() + vec2(10.0, 0.0),
            Align2::LEFT_CENTER,
            screenshot.short_date(),
            FontId::proportional(12.5),
            Color32::WHITE,
        );
        // The instance goes on the other side, cut short if the two do not fit.
        let room = foot.right() - 10.0 - (date.right() + 14.0);
        if let Some(instance) = instance.filter(|_| room > 24.0) {
            let color = Color32::from_white_alpha(200);
            let mut text = LayoutJob::simple_singleline(instance.to_string(), FontId::proportional(12.5), color);
            text.wrap = TextWrapping::truncate_at_width(room);
            let written = ui.painter().layout_job(text);
            let corner = pos2(foot.right() - 10.0 - written.size().x, foot.center().y - written.size().y / 2.0);
            ui.painter().galley(corner, written, color);
        }
        let border = Stroke::new(2.0, style::text_green(ui));
        ui.painter().rect_stroke(rect, RADIUS, border, StrokeKind::Inside);
    }
    response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// What is shown while there are no screenshots yet.
pub fn empty(ui: &mut Ui, found: usize) {
    let center = ui.max_rect().center() - Vec2::new(0.0, 40.0);
    let (text, dim) = (ui.visuals().text_color(), ui.visuals().weak_text_color());
    let painter = ui.painter();
    painter.text(center, Align2::CENTER_CENTER, icon::PHOTO, style::icon_font(44.0), dim);
    let below = center + vec2(0.0, 50.0);
    painter.text(below, Align2::CENTER_CENTER, "No screenshots yet", style::bold_font(18.0), text);
    let detail = if found == 0 {
        "Press F2 in Minecraft and the screenshot will show up here on its own.".to_string()
    } else {
        format!("Your instances have {}; they will show up here once collected.", count_text(found))
    };
    painter.text(below + vec2(0.0, 28.0), Align2::CENTER_CENTER, detail, FontId::proportional(14.5), dim);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(names: &[&str]) -> (tempfile::TempDir, Vec<Screenshot>) {
        let tmp = tempfile::tempdir().unwrap();
        for n in names {
            std::fs::write(tmp.path().join(n), b"x").unwrap();
        }
        let screenshots = craftshots_core::library::list_all(tmp.path());
        (tmp, screenshots)
    }

    #[test]
    fn each_month_starts_a_new_row_with_its_title() {
        let (_tmp, screenshots) = list(&[
            "2026-12-03_10.00.00.png",
            "2026-12-02_10.00.00.png",
            "2026-12-01_10.00.00.png",
            "2026-11-30_10.00.00.png",
        ]);
        let (rows, height) = rows(&screenshots, 2, 100.0);
        let contents: Vec<&Content> = rows.iter().map(|f| &f.content).collect();
        assert_eq!(
            contents,
            [
                &Content::Month(0, 3),
                &Content::Shots(0..2),
                &Content::Shots(2..3),
                &Content::Month(3, 1),
                &Content::Shots(3..4),
            ]
        );
        assert!(rows.windows(2).all(|f| f[0].y + f[0].height <= f[1].y));
        assert!(height > rows[4].y + rows[4].height);
    }

    #[test]
    fn only_scrolls_if_the_screenshot_is_out_of_view() {
        let names: Vec<String> = (1..=28).map(|d| format!("2026-02-{d:02}_10.00.00.png")).collect();
        let (_tmp, screenshots) = list(&names.iter().map(String::as_str).collect::<Vec<_>>());
        let (rows, _) = rows(&screenshots, 2, 100.0);
        assert_eq!(scroll_to(&rows, 0, 0.0, 500.0), None);
        let y = scroll_to(&rows, 27, 0.0, 500.0).unwrap();
        assert_eq!(scroll_to(&rows, 27, y, 500.0), None, "after scrolling it is in view");
        assert_eq!(scroll_to(&rows, 0, y, 500.0), Some(0.0));
    }
}
