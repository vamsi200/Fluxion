use egui::{Color32, Response};

pub const HOVER_SECONDS: f32 = 0.08;
pub const STATE_SECONDS: f32 = 0.12;

pub fn mix(from: Color32, to: Color32, amount: f32) -> Color32 {
    let amount = amount.clamp(0.0, 1.0);
    let channel = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * amount).round() as u8;
    Color32::from_rgba_premultiplied(
        channel(from.r(), to.r()),
        channel(from.g(), to.g()),
        channel(from.b(), to.b()),
        channel(from.a(), to.a()),
    )
}

pub fn hover(response: &Response, resting: Color32, raised: Color32) -> Color32 {
    let amount = response.ctx.animate_bool_with_time(
        response.id.with("craft_hover"),
        response.hovered(),
        HOVER_SECONDS,
    );
    mix(resting, raised, amount)
}
