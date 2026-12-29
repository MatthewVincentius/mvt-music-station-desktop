use super::*;

pub(super) const SPEEDS: [u16; 5] = [50, 75, 100, 150, 200];

pub(super) fn parse_speed(value: &str) -> u16 {
    value
        .trim()
        .parse()
        .ok()
        .filter(|n| SPEEDS.contains(n))
        .unwrap_or(100)
}

pub(super) fn distance(delta: ScrollDelta, speed: u16) -> f32 {
    let raw = match delta {
        ScrollDelta::Lines(p) => p.y * (128. / 3.),
        ScrollDelta::Pixels(p) => f32::from(p.y),
    };
    raw.clamp(-128., 128.) * speed as f32 / 100.
}

// Limit queued travel to three ticks and discard momentum on reversal.
pub(super) fn retarget(
    y: f32,
    target: f32,
    velocity: f32,
    dy: f32,
    speed: u16,
    limit: f32,
) -> (f32, f32) {
    let (base, v) = if dy * (target - y) < 0. || dy * velocity < 0. {
        (y, 0.)
    } else {
        (target, velocity)
    };
    let backlog = 3. * 128. * speed as f32 / 100.;
    (
        (base + dy)
            .clamp(y - backlog, y + backlog)
            .clamp(-limit, 0.),
        v,
    )
}

// Exact critically damped spring. Limit the first step after an idle UI tick.
pub(super) fn step(position: f32, target: f32, velocity: f32, dt: f32) -> (f32, f32) {
    let dt = if velocity == 0. { dt.min(0.016) } else { dt };
    let omega = 17.;
    let x = position - target;
    let k = velocity + omega * x;
    let decay = (-omega * dt).exp();
    (
        target + (x + k * dt) * decay,
        (velocity - omega * k * dt) * decay,
    )
}

impl MvtApp {
    pub(super) fn scroll_settings(&self, t: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .p_5()
            .rounded_2xl()
            .bg(t.bg_surface)
            .border_1()
            .border_color(t.border_strong)
            .flex()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w(px(145.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.text)
                            .child(self.tr("Kecepatan Gulir", "Scroll Speed")),
                    )
                    .child(div().text_xs().text_color(t.text_dim).child(self.tr(
                        "Atur jarak gulir per tik. Default 100%.",
                        "Adjust the distance per wheel tick. Default 100%.",
                    ))),
            )
            .child(
                div().flex().flex_wrap().items_center().gap_2().children(
                    SPEEDS
                        .into_iter()
                        .map(|speed| {
                            let active = self.scroll_speed == speed;
                            div()
                                .id(("scroll-speed", speed as usize))
                                .cursor_pointer()
                                .px_3()
                                .py_2()
                                .rounded_xl()
                                .border_1()
                                .border_color(if active { t.accent_teal } else { t.border })
                                .bg(if active { rgba(0x14b8a626) } else { t.bg_card })
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(if active { t.text } else { t.text_muted })
                                .hover(|s| s.bg(t.bg_card_hover).text_color(t.text))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.scroll_speed = speed;
                                    if let Ok(conn) = this.db.lock() {
                                        let _ = db::set_setting(
                                            &conn,
                                            "SCROLL_SPEED",
                                            &speed.to_string(),
                                        );
                                    }
                                    cx.notify();
                                }))
                                .child(format!("{speed}%"))
                        })
                        .collect::<Vec<_>>(),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn speed_and_motion() {
        assert_eq!(parse_speed(""), 100);
        assert_eq!(parse_speed("0"), 100);
        for speed in SPEEDS {
            assert_eq!(parse_speed(&speed.to_string()), speed);
            let target = distance(ScrollDelta::Lines(point(0., -6.)), speed);
            assert_eq!(target, -128. * speed as f32 / 100.);
            let (mut y, mut v) = step(0., target, 0., 0.045);
            assert!(y < 0. && y > target * 0.05);
            for _ in 0..50 {
                let last = y;
                (y, v) = step(y, target, v, 0.016);
                assert!(y <= last && y >= target);
            }
            assert!((y - target).abs() < 0.1);
        }
    }
    #[test]
    fn reversal_and_bounds() {
        assert_eq!(retarget(-200., -350., -300., 128., 100, 900.), (-72., 0.));
        assert_eq!(
            retarget(-200., -550., -300., -128., 100, 900.),
            (-584., -300.)
        );
        assert_eq!(retarget(-200., -200., 0., -256., 200, 300.), (-300., 0.));
        assert_eq!(retarget(-20., -20., 0., 128., 100, 300.), (0., 0.));
    }
}
