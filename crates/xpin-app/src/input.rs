//! Single-line filter. Native IMEs exchange UTF-16 positions; the view holds
//! UTF-8 byte ranges at grapheme boundaries and shapes the line once per paint.
use gpui::{prelude::*, *};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub struct Search {
    pub focus: FocusHandle,
    pub text: String,
    selection: Range<usize>,
    composing: Option<Range<usize>>,
    metrics: Option<(ShapedLine, Point<Pixels>)>,
    anchor: Option<usize>,
}
fn byte_at(text: &str, offset: usize) -> usize {
    let mut units = 0;
    for (at, c) in text.char_indices() {
        if units + c.len_utf16() > offset {
            return at;
        }
        units += c.len_utf16();
    }
    text.len()
}
fn bytes(text: &str, utf16: Range<usize>) -> Range<usize> {
    byte_at(text, utf16.start)..byte_at(text, utf16.end.max(utf16.start))
}

impl Search {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            text: String::new(),
            selection: 0..0,
            composing: None,
            metrics: None,
            anchor: None,
        }
    }
    fn units(&self, r: Range<usize>) -> Range<usize> {
        self.text[..r.start].encode_utf16().count()..self.text[..r.end].encode_utf16().count()
    }
    fn at(&self, p: Point<Pixels>) -> usize {
        self.metrics
            .as_ref()
            .filter(|(line, _)| line.text.as_ref() == self.text)
            .map_or(self.text.len(), |(line, pos)| {
                line.closest_index_for_x(p.x - pos.x)
            })
    }
    pub fn clear(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        self.selection = 0..self.text.len();
        self.composing = None;
        self.replace_text_in_range(None, "", win, cx);
    }
    fn replace(
        &mut self,
        r: Option<Range<usize>>,
        s: &str,
        marked: bool,
        selected: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let r = r
            .map(|r| bytes(&self.text, r))
            .or_else(|| self.composing.take())
            .unwrap_or(self.selection.clone());
        let s: String = s.chars().filter(|c| !c.is_control()).take(256).collect();
        let end = r.start + s.len();
        self.selection = selected
            .map(|sel| {
                let u = bytes(&s, sel);
                r.start + u.start..r.start + u.end
            })
            .unwrap_or(end..end);
        self.composing = (marked && !s.is_empty()).then_some(r.start..end);
        self.text.replace_range(r, &s);
        self.metrics = None;
        self.anchor = None;
        w.notify_text_input_changed(&self.focus);
        cx.notify();
    }
    fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.composing.is_some() {
            return;
        }
        let cmd = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;
        let a = self.selection.start;
        let b = self.selection.end;
        let prev = self.text[..a]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(n, _)| n);
        let next = self.text[b..]
            .graphemes(true)
            .next()
            .map_or(b, |g| b + g.len());
        let key = event.keystroke.key.as_str();
        match key {
            "a" if cmd => self.selection = 0..self.text.len(),
            "v" if cmd => {
                if let Some(v) = cx.read_from_clipboard().and_then(|d| d.text()) {
                    self.replace_text_in_range(None, &v, w, cx);
                }
            }
            "c" | "x" if cmd => {
                if a != b {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.text[a..b].to_string()));
                }
                if key == "x" {
                    self.replace_text_in_range(None, "", w, cx);
                }
            }
            "backspace" | "delete" => {
                if a == b {
                    self.selection = if key == "backspace" { prev..b } else { a..next };
                }
                self.replace_text_in_range(None, "", w, cx);
            }
            "left" | "right" | "home" | "end" => {
                let i = match key {
                    "home" => 0,
                    "end" => self.text.len(),
                    "left" => {
                        if a != b {
                            a
                        } else {
                            prev
                        }
                    }
                    _ => {
                        if a != b {
                            b
                        } else {
                            next
                        }
                    }
                };
                self.selection = i..i;
                w.notify_text_selection_changed(&self.focus);
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl EntityInputHandler for Search {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let r = bytes(&self.text, r);
        *actual = Some(self.units(r.clone()));
        Some(self.text[r].to_string())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.units(self.selection.clone()),
            reversed: false,
        })
    }
    fn set_selected_text_range(&mut self, r: Range<usize>, w: &mut Window, cx: &mut Context<Self>) {
        self.selection = bytes(&self.text, r);
        w.notify_text_selection_changed(&self.focus);
        cx.notify();
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.text.encode_utf16().count())
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.composing.clone().map(|r| self.units(r))
    }
    fn unmark_text(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.composing = None;
        w.notify_text_input_changed(&self.focus);
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(r, text, false, None, w, cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        sel: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(r, text, true, sel, w, cx);
    }
    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        b: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let Some((line, origin)) = &self.metrics else {
            return Some(b);
        };
        let r = bytes(&self.text, r);
        Some(Bounds::from_corners(
            point(origin.x + line.x_for_index(r.start), b.top()),
            point(origin.x + line.x_for_index(r.end), b.bottom()),
        ))
    }
    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.text[..self.at(p)].encode_utf16().count())
    }
}
impl Render for Search {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = self.text.clone();
        let selection = self.selection.clone();
        let input = cx.entity();
        let focus = self.focus.clone();
        div()
            .id("search-text")
            .size_full()
            .overflow_hidden()
            .cursor(CursorStyle::IBeam)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &MouseDownEvent, w, cx| {
                    s.focus.focus(w, cx);
                    let i = s.at(e.position);
                    s.anchor = Some(i);
                    s.selection = if e.click_count > 1 {
                        0..s.text.len()
                    } else {
                        i..i
                    };
                    w.notify_text_selection_changed(&s.focus);
                    cx.notify();
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(|s, _, _, _| s.anchor = None))
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, w, cx| {
                if let Some(i) = s.anchor
                    && e.pressed_button == Some(MouseButton::Left)
                {
                    let n = s.at(e.position);
                    s.selection = i.min(n)..i.max(n);
                    w.notify_text_selection_changed(&s.focus);
                    cx.notify();
                }
            }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, w, cx| {
                        w.handle_input(&focus, ElementInputHandler::new(b, input.clone()), cx);
                        let run = w.text_style().to_run(content.len());
                        let line =
                            w.text_system()
                                .shape_line(content.into(), px(13.), &[run], None);
                        let x1 = line.x_for_index(selection.start);
                        let x2 = line.x_for_index(selection.end);
                        let origin = point(
                            b.left() - (x2 + px(2.) - b.size.width).max(px(0.)),
                            b.center().y - px(10.),
                        );
                        if focus.is_focused(w) {
                            let color = if x1 == x2 {
                                rgb(0x308afa)
                            } else {
                                rgb(0x308afa).opacity(0.22)
                            };
                            w.paint_quad(fill(
                                Bounds::new(
                                    point(origin.x + x1, origin.y + px(1.)),
                                    size((x2 - x1).max(px(1.5)), px(18.)),
                                ),
                                color,
                            ));
                        }
                        let _ = line.paint(origin, px(20.), TextAlign::Left, None, w, cx);
                        input.update(cx, |s, _| s.metrics = Some((line, origin)));
                    },
                )
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn ime_offsets_respect_surrogate_pairs() {
        let s = "查找🚀应用";
        assert_eq!(&s[super::bytes(s, 2..4)], "🚀");
        assert_eq!(&s[super::bytes(s, 4..50)], "应用");
    }
}
