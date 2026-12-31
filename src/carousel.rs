//! The Home hero carousel, rewritten from scratch.
//!
//! Each slide is a full-bleed backdrop that dissolves in over the last one with a slow Ken Burns
//! settle, while its caption arrives a line at a time. The dissolve and zoom are Rune live
//! bindings (`Tween`s read at draw time), so an animating slide never rebuilds the view. Only two
//! image layers exist: the outgoing one under the incoming one, dropped after the fade without an
//! exit transition (Rune paints exiting layers above the rest, which used to ghost older art over
//! every turn). Backdrops are requested at priority ahead of the poster queue, and a turn waits
//! briefly for its backdrop before advancing anyway, so the carousel never hangs on a slow image.

use super::*;

/// How long one backdrop dissolves into the next.
const FADE: Duration = Duration::from_millis(950);
/// How long a fresh backdrop settles from its Ken Burns zoom to full frame.
const ZOOM: Duration = Duration::from_millis(7500);
/// The zoom's starting scale: a touch over 1 crops in, so the frame stays covered while it moves.
const ZOOM_FROM: f32 = 1.055;
/// How long a due turn waits for its next backdrop before advancing with what it has.
const WAIT: Duration = Duration::from_millis(1500);
/// Cascade between the caption's lines on entrance.
const COPY_STEP: f32 = 0.055;

/// The progress dot's fill: a render-time tween across `HERO_EVERY`.
pub fn dot_fill() -> Tween<[f32; 4]> {
    Tween::linear([0.0, 0.0, 0.0, 8.0], [0.0, 0.0, DOT_W, 8.0], HERO_EVERY)
}

fn order(s: &State) -> Vec<(HeroSource, usize)> { crate::hero_order(s) }

/// The backdrop image key for hero slide `i` in `order`, without cloning any metadata.
fn image_key(s: &State, order: &[(HeroSource, usize)], i: usize) -> Option<String> {
    if order.is_empty() { return None }
    let (src, n) = order[i % order.len()];
    let m = match src {
        HeroSource::Catalog(c) => s.items.get(&c)?.get(n)?,
        HeroSource::Watchlist => s.saved.get(n)?,
        HeroSource::UpNext => s.library.get(n)?,
    };
    hero_img(backdrop(m))
}

/// The backdrop image key for hero slide `i` (the public seam for tests and prefetching).
pub fn image_key_at(s: &State, i: usize) -> Option<String> {
    let order = order(s);
    image_key(s, &order, i)
}

/// Start the incoming dissolve: the old backdrop stays underneath at full strength, the new one
/// mounts above it at opacity 0 and zooms in while fading to 1.
fn dissolve_to(s: &mut State, key: String) {
    s.hero_prev = s.hero_bg.take();
    s.hero_prev_zoom = std::mem::replace(&mut s.hero_zoom, Tween::linear(ZOOM_FROM, 1.0, ZOOM));
    s.hero_fade = Tween::linear(0.0, 1.0, FADE);
    s.hero_bg = Some(key);
    s.hero_prev_until = Some(Instant::now() + FADE + Duration::from_millis(160));
}

/// Show slide `i` for a full `HERO_EVERY`, restarting its dot fill and highlighting/prefetching
/// the slides around it.
pub fn show(s: &mut State, i: usize) {
    let order = order(s);
    for k in [i, i + 1] {
        if let Some(key) = image_key(s, &order, k)
            && !s.images.contains_key(&key) && !s.requested.contains(&key) {
            want_priority(s, [key]);
        }
    }
    s.hero = i;
    s.hero_at = Instant::now();
    s.hero_wait = None;
    s.hero_fill = dot_fill();
    s.hero_round += 1;
}

/// Called from `poll`: keeps the visible backdrop in step with what is decoded, prefetches the
/// next one, and advances the carousel when its turn is up. True when the view must rebuild.
pub fn tick(s: &mut State, tx: &mut Tx) -> bool {
    let mut changed = false;
    // The outgoing backdrop only needs to live until the dissolve above it is done.
    if let Some(until) = s.hero_prev_until && Instant::now() >= until {
        s.hero_prev = None;
        s.hero_prev_until = None;
    }
    if s.page != Page::Home { return false }
    let order = order(s);
    if order.is_empty() { return false }
    let cur = s.hero % order.len();
    if let Some(key) = image_key(s, &order, cur) {
        if s.images.contains_key(&key) {
            if s.hero_bg.as_deref() != Some(key.as_str()) {
                dissolve_to(s, key);
                changed = true;
            }
        } else if !s.requested.contains(&key) {
            want_priority(s, [key]);
        }
    }
    if let Some(next) = image_key(s, &order, cur + 1)
        && !s.images.contains_key(&next) && !s.requested.contains(&next) {
        want_priority(s, [next]);
    }
    if !s.focused || order.len() < 2 { return changed }
    let left = HERO_EVERY.saturating_sub(s.hero_at.elapsed());
    if !left.is_zero() {
        tx.wake_after(left);
        return changed;
    }
    let next = (cur + 1) % order.len();
    if let Some(key) = image_key(s, &order, next)
        && !s.images.contains_key(&key) && !s.requested.contains(&key) {
        want_priority(s, [key]);
    }
    let ready = image_key(s, &order, next).is_none_or(|k| s.images.contains_key(&k));
    let waited = *s.hero_wait.get_or_insert_with(Instant::now);
    if !ready && waited.elapsed() < WAIT {
        tx.wake_after(Duration::from_millis(100));
        return changed;
    }
    show(s, next);
    tx.wake_after(HERO_EVERY);
    changed | true
}

/// The hero's caption: kicker, title, facts, synopsis and the Watch button, each line rising in
/// after the one before it. The whole block is keyed by title so the outgoing caption leaves
/// quickly (0.22 s fade) while the new one arrives in a cascade.
fn caption(s: &State, m: &Value, kicker: String, ty: &str, id: &str) -> El {
    let mut parts: Vec<El> = Vec::new();
    if !kicker.is_empty() {
        parts.push(row().gap(10.0).center_y()
            .child(row().h(24.0).px(8.0).radius(5.0).center().fill(ink(0.85))
                .child(label(kicker.to_uppercase(), 12.0, 700.0, Color::BLACK))));
    }
    parts.push(label(s_(&m["name"]).to_string(), 64.0, 700.0, Color::WHITE)
        .font(TextStyle::new(64.0, 700.0).tracking(-1.5).lh(70.0)).wrap().max_lines(2));
    let mut facts = row().gap(10.0).center_y().child(label(meta_line(m), 15.0, 500.0, ink(0.85)));
    if let Some(r) = m["imdbRating"].as_str().filter(|r| !r.is_empty()) { facts = facts.child(badge(format!("IMDb {r}"))) }
    parts.push(facts);
    parts.push(label(s_(&m["description"]).to_string(), 17.0, 400.0, ink(0.72))
        .font(TextStyle::new(17.0, 400.0).lh(25.0)).wrap().max_lines(3).w(580.0));
    let (cty, cid) = (ty.to_string(), id.to_string());
    parts.push(primary(s, "watch", "Watch now").self_start()
        .on_press(move |s: &mut State| open_meta(s, cty.clone(), cid.clone())));

    let mut info = col().key(format!("hero-info-{id}")).w(640.0).gap(14.0)
        .transition(Transition::asymmetric(Transition::none(), Transition::opacity())
            .springs(SpringPair::new(Spring::new(0.05, 0.0), Spring::new(0.22, 0.0))));
    for (i, part) in parts.into_iter().enumerate() {
        info = info.child(part
            .transition(Transition::asymmetric(Transition::offset(0.0, 14.0).combined(Transition::opacity()), Transition::opacity())
                .springs(SpringPair::new(Spring::new(0.55, 0.0), Spring::new(0.22, 0.0))))
            .enter_delay(0.04 + COPY_STEP * i as f32));
    }
    info
}

/// Clickable progress dots: the active one stretches into a track that fills over the slide's
/// turn, and the rest are quiet pips.
fn dots(s: &State, n: usize) -> El {
    let mut row = row().gap(8.0).center_y();
    let active = s.hero % n.max(1);
    for i in 0..n {
        let on = i == active;
        let mut dot = el().key(format!("dot-{i}")).h(8.0).w(if on { DOT_W } else { 8.0 }).radius(4.0)
            .fill(ink(0.35)).clip_rounded(4.0).motion(motion::SNAPPY);
        if on && s.focused {
            dot = dot.child(el().key(format!("fill-{}", s.hero_round)).h(8.0).w(DOT_W)
                .fill(Color::WHITE).live_rect(&s.hero_fill));
        }
        row = row.child(tap(dot).on_press(move |s: &mut State| show(s, i)));
    }
    row
}

/// The carousel element: backdrop stack, scrims, caption and progress dots.
pub fn view(s: &State) -> El {
    let picks = hero_picks(s);
    let Some((m, kicker, _)) = (if picks.is_empty() { None } else { Some(&picks[s.hero % picks.len()]) }) else {
        return el().w_full().h(HERO_H + top(s))
    };
    let (ty, id) = (s_(&m["type"]).to_string(), s_(&m["id"]).to_string());

    // Art: a clipped frame of at most two decoded backdrops. The outgoing one sits underneath;
    // the current one fades and settles over it. No exit transitions: dropped art disappears in
    // the same frame instead of ghosting over the top.
    let mut art = el().key("hero-art").fill(ink(0.05)).clip_rounded(0.0);
    if s.hero_prev != s.hero_bg
        && let Some(key) = &s.hero_prev && let Some(img) = s.images.get(key) {
        art = art.child(all(el().key(format!("hero-bg-{key}")).pixels_fit(img.pixels(), SurfaceFit::Fill)
            .live_scale(&s.hero_prev_zoom)));
    }
    if let Some(key) = &s.hero_bg && let Some(img) = s.images.get(key) {
        art = art.child(all(el().key(format!("hero-bg-{key}")).pixels_fit(img.pixels(), SurfaceFit::Fill)
            .live_opacity(&s.hero_fade).live_scale(&s.hero_zoom)));
    }

    // Scrims over the art for a legible caption over any still.
    let [_, side, fade, scrim] = backdrop_layer(s, None);
    let info = caption(s, m, kicker.clone(), &ty, &id);

    let mut hero = el().key("hero").w_full().h(HERO_H + top(s)).clip_rounded(0.0);
    // Ask for the current backdrop the moment the hero first lays out (headless tests and first
    // paint before the poll loop runs).
    if let Some(key) = image_key_at(s, s.hero) {
        hero = hero.on_layout_tx(move |s: &mut State, _, tx| { tx.live_only(); want(s, [key.clone()]); });
    }
    hero.child(all(art)).child(side).child(fade).child(scrim)
        .child(info.pin(Some(PAD), None, None, Some(40.0)))
        .child(dots(s, picks.len()).pin(None, None, Some(PAD), Some(56.0)))
}
