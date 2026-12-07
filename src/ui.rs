//! Everything drawn on screen. Also records the clickable areas in `app.hits`.

use super::*;
use crate::theme::{mix, Theme};
use ratatui::{widgets::BorderType, Frame};

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

fn width(s: &str) -> usize {
    Span::raw(s).width()
}

/// Truncates to a display width, adding an ellipsis.
fn fit(s: &str, max: usize) -> String {
    if width(s) <= max {
        return s.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        let w = width(c.encode_utf8(&mut [0; 4]));
        if used + w + 1 > max {
            break;
        }
        used += w;
        out.push(c);
    }
    if max > 0 {
        out.push('…');
    }
    out
}

fn fg(c: Color) -> Style {
    Style::default().fg(c)
}

fn bold(c: Color) -> Style {
    fg(c).add_modifier(Modifier::BOLD)
}

fn pill(t: &Theme, on: bool, color: Color) -> Style {
    if on {
        Style::default().fg(color).bg(t.select).add_modifier(Modifier::BOLD)
    } else {
        fg(t.dim)
    }
}

/// Border colour of a panel that does not have focus: barely there.
fn quiet_border(t: &Theme) -> Color {
    mix(t.faint, t.bg, 0.45)
}

fn panel<'a>(t: &Theme, title: impl Into<String>, focused: bool) -> Block<'a> {
    panel_colored(t, title, focused, if focused { t.accent } else { quiet_border(t) })
}

fn panel_colored<'a>(
    t: &Theme,
    title: impl Into<String>,
    focused: bool,
    border_color: Color,
) -> Block<'a> {
    let title = title.into();
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(fg(border_color));
    if title.is_empty() {
        block
    } else {
        block.title(Span::styled(
            format!(" {title} "),
            bold(if focused { border_color } else { t.dim }),
        ))
    }
}

/// Panel block that subtly pulses its border with sub-bass when Beat Borders is enabled.
fn panel_fx<'a>(app: &App, title: impl Into<String>, focused: bool) -> Block<'a> {
    let t = &app.theme;
    let base = if focused { t.accent } else { quiet_border(t) };
    let border = if app.lib.effects.beat_borders && app.pb.active && !app.pb.paused {
        let bass = app.viz.bass as f64;
        if app.lib.effects.rainbow_spectrum {
            let hue = (app.viz.phase * 22.0 + if focused { 0.0 } else { 140.0 }).rem_euclid(360.0);
            let prism = crate::effects::hsv_to_rgb(hue, 0.85, 0.92);
            mix(base, prism, if focused { 0.35 + bass * 0.55 } else { bass * 0.48 })
        } else if focused {
            mix(t.accent, t.bright, bass * 0.55)
        } else {
            mix(t.faint, t.accent, bass * 0.55)
        }
    } else {
        base
    };
    panel_colored(t, title, focused, border)
}

fn list<'a>(t: &Theme, items: Vec<ListItem<'a>>, block: Block<'a>) -> List<'a> {
    List::new(items)
        .block(block)
        .highlight_style(Style::default().bg(t.select))
        .highlight_symbol("▌ ")
        .repeat_highlight_symbol(true)
}

/// A button that is also registered as a hit area. Returns its width.
fn button(
    f: &mut Frame,
    hits: &mut Vec<(Rect, ButtonAction)>,
    x: u16,
    y: u16,
    label: &str,
    style: Style,
    action: ButtonAction,
) -> u16 {
    let w = width(label) as u16;
    let area = f.area();
    if x + w <= area.right() && y < area.bottom() {
        let r = Rect::new(x, y, w, 1);
        f.render_widget(Paragraph::new(Span::styled(label.to_string(), style)), r);
        hits.push((r, action));
    }
    w
}

/// A horizontal run of buttons starting inside `area`.
fn button_row(
    f: &mut Frame,
    hits: &mut Vec<(Rect, ButtonAction)>,
    area: Rect,
    defs: Vec<(String, Style, Option<ButtonAction>)>,
) {
    let mut x = area.x;
    for (label, style, action) in defs {
        let w = width(&label) as u16;
        if x + w > area.right() {
            break;
        }
        let r = Rect::new(x, area.y, w, 1);
        f.render_widget(Paragraph::new(Span::styled(label, style)), r);
        if let Some(a) = action {
            hits.push((r, a));
        }
        x += w + 1;
    }
}

fn inner(r: Rect) -> Rect {
    Rect::new(
        r.x + 1,
        r.y + 1,
        r.width.saturating_sub(2),
        r.height.saturating_sub(2),
    )
}

fn empty_state(f: &mut Frame, t: &Theme, area: Rect, block: Block, headline: &str, hint: &str) {
    let pad = area.height.saturating_sub(6) / 2;
    let mut lines: Vec<Line> = (0..pad).map(|_| Line::from("")).collect();
    lines.push(Line::from(Span::styled(headline.to_string(), bold(t.text))));
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(hint.to_string(), fg(t.dim))));
    f.render_widget(
        Paragraph::new(lines)
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true })
            .block(block),
        area,
    );
}

// ---------------------------------------------------------------------------
// Two-line media rows (tracks and releases)
// ---------------------------------------------------------------------------

struct Row {
    thumb: Option<PathBuf>,
    /// Up to 4 columns before the title: number, play state, ...
    lead: (String, Style),
    title: String,
    title_color: Color,
    title_album_id: Option<u64>,
    artist: String,
    album: String,
    meta: String,
    plays: (String, Style),
    right: (String, Style),
    badge: (String, Style),
    queue_next: Option<QueueNextTarget>,
}

impl Row {
    fn new(t: &Theme, title: String) -> Self {
        Row {
            thumb: None,
            lead: (String::new(), fg(t.dim)),
            title,
            title_color: t.bright,
            title_album_id: None,
            artist: String::new(),
            album: String::new(),
            meta: String::new(),
            plays: (String::new(), fg(t.dim)),
            right: (String::new(), fg(t.dim)),
            badge: (String::new(), fg(t.accent)),
            queue_next: None,
        }
    }

    /// `y` is the screen row of the second line when the item is visible.
    fn build(
        self,
        t: &Theme,
        area: Rect,
        y: Option<u16>,
        mouse: (u16, u16),
        hits: &mut HitAreas,
        art: &mut Art,
    ) -> ListItem<'static> {
        let total = (area.width as usize).saturating_sub(2 + 2 + 1);

        let mut l1 = Vec::new();
        let mut l2 = Vec::new();
        match (&self.thumb, y) {
            (Some(path), Some(y)) => {
                art.queue(path.clone(), Rect::new(area.x + 3, y - 1, 4, 2));
                l1.push(Span::raw("    "));
                l2.push(Span::raw("    "));
            }
            _ => {
                let blank = Span::styled(" ·  ", Style::default().fg(t.faint).bg(t.panel));
                l1.push(blank);
                l2.push(Span::styled("    ", Style::default().bg(t.panel)));
            }
        }
        l1.push(Span::raw("  "));
        l2.push(Span::raw("  "));
        let lead_str = format!("{:<4}", self.lead.0);
        let lead_w = width(&lead_str);
        let left_w = 4 + 2 + lead_w;
        l1.push(Span::styled(lead_str, self.lead.1));
        l2.push(Span::raw(" ".repeat(lead_w)));

        let right_w = width(&self.right.0);
        let has_queue_next = self.queue_next.is_some();
        let q_gap = if has_queue_next && right_w > 0 { 1 } else { 0 };
        let q_w = if has_queue_next { 3 } else { 0 }; // " ≡ "
        let show_plays = !self.plays.0.is_empty() && total >= 46;
        let plays_w = if show_plays { width(&self.plays.0) } else { 0 };
        let plays_gap = if show_plays && right_w > 0 { 2 } else { 0 };
        let w1 = total.saturating_sub(left_w + plays_w + plays_gap + right_w + q_gap + q_w + 2);
        let title = fit(&self.title, w1);
        let title_w = width(&title);
        let pad = w1.saturating_sub(title_w) + 2;
        let mut title_style = bold(self.title_color);
        if let Some(album_id) = self.title_album_id {
            title_style = title_style.add_modifier(Modifier::UNDERLINED);
            if let Some(y2) = y {
                let r = Rect::new(area.x + 3 + left_w as u16, y2.saturating_sub(1), title_w as u16, 1);
                if rect_contains(r, mouse.0, mouse.1) {
                    title_style = bold(t.accent).add_modifier(Modifier::UNDERLINED);
                }
                hits.album_id_links.push((r, album_id, self.title.clone()));
            }
        }
        l1.push(Span::styled(title, title_style));
        l1.push(Span::raw(" ".repeat(pad)));
        if show_plays {
            l1.push(Span::styled(self.plays.0, self.plays.1));
            if plays_gap > 0 {
                l1.push(Span::raw("  "));
            }
        }
        l1.push(Span::styled(self.right.0, self.right.1));
        if let Some(target) = self.queue_next {
            if q_gap > 0 {
                l1.push(Span::raw(" "));
            }
            let btn_x = area.x + 3 + (left_w + title_w + pad + plays_w + plays_gap + right_w + q_gap) as u16;
            let mut btn_style = fg(t.dim);
            if let Some(y2) = y {
                let btn_r = Rect::new(btn_x, y2.saturating_sub(1), q_w as u16, 1);
                if btn_r.right() <= area.right().saturating_sub(1) {
                    if rect_contains(btn_r, mouse.0, mouse.1) {
                        btn_style = pill(t, true, t.accent);
                    }
                    hits.queue_next_btns.push((btn_r, target));
                }
            }
            l1.push(Span::styled(" ≡ ", btn_style));
        }

        let q_trail = usize::from(has_queue_next && !self.badge.0.is_empty());
        let w2 = total.saturating_sub(left_w + width(&self.badge.0) + q_trail + 2);
        let mut used = 0;
        let mut x = area.x + 3 + left_w as u16;
        if !self.artist.is_empty() {
            let shown = fit(&self.artist, w2);
            let w = width(&shown);
            let mut style = fg(t.warm).add_modifier(Modifier::UNDERLINED);
            if let Some(y) = y {
                let r = Rect::new(x, y, w as u16, 1);
                if rect_contains(r, mouse.0, mouse.1) {
                    style = fg(t.bright).add_modifier(Modifier::UNDERLINED);
                }
                hits.artist_links.push((r, self.artist.clone()));
            }
            l2.push(Span::styled(shown, style));
            used += w;
            x += w as u16;
        }
        if !self.album.is_empty() && used + 6 < w2 {
            let sep = if used > 0 { " · " } else { "" };
            l2.push(Span::styled(sep, fg(t.faint)));
            used += width(sep);
            x += width(sep) as u16;
            let shown = fit(&self.album, w2 - used);
            let w = width(&shown);
            let mut style = fg(t.dim).add_modifier(Modifier::UNDERLINED);
            if let Some(y) = y {
                let r = Rect::new(x, y, w as u16, 1);
                if rect_contains(r, mouse.0, mouse.1) {
                    style = fg(t.bright).add_modifier(Modifier::UNDERLINED);
                }
                hits.album_links
                    .push((r, self.artist.clone(), self.album.clone()));
            }
            l2.push(Span::styled(shown, style));
            used += w;
        }
        if !self.meta.is_empty() && used + 4 < w2 {
            let sep = if used > 0 { " · " } else { "" };
            let shown = fit(&format!("{sep}{}", self.meta), w2 - used);
            used += width(&shown);
            l2.push(Span::styled(shown, fg(t.dim)));
        }
        l2.push(Span::raw(" ".repeat(w2.saturating_sub(used) + 2)));
        l2.push(Span::styled(self.badge.0, self.badge.1));
        if q_trail > 0 {
            l2.push(Span::raw(" "));
        }

        ListItem::new(vec![Line::from(l1), Line::from(l2)])
    }
}

/// Screen row of the second line of item `i` in a two-line list, if visible.
fn second_line(area: Rect, offset: usize, i: usize) -> Option<u16> {
    let rel = i.checked_sub(offset)?;
    let y = area.y as usize + 2 + rel * 2;
    (y + 1 < area.bottom() as usize).then_some(y as u16)
}

/// Scrolls `state` so its selection is on screen and returns the rows of a
/// two-line list in `area` (a bordered block) that need building.
fn window(state: &mut ListState, len: usize, area: Rect) -> std::ops::Range<usize> {
    let visible = (inner(area).height as usize / 2).max(1);
    let mut off = state.offset().min(len.saturating_sub(visible));
    if let Some(sel) = state.selected().map(|s| s.min(len.saturating_sub(1))) {
        if sel < off {
            off = sel;
        } else if sel >= off + visible {
            off = sel + 1 - visible;
        }
    }
    *state.offset_mut() = off;
    off..(off + visible).min(len)
}

/// Draws the rows `range` built from a longer list, highlighting `state`'s selection.
fn render_window(
    f: &mut Frame,
    t: &Theme,
    items: Vec<ListItem<'static>>,
    block: Block<'static>,
    area: Rect,
    state: &ListState,
    range: std::ops::Range<usize>,
) {
    let selected = state
        .selected()
        .and_then(|s| s.checked_sub(range.start))
        .filter(|&s| s < range.len());
    let mut local = ListState::default().with_selected(selected);
    f.render_stateful_widget(list(t, items, block), area, &mut local);
}

fn duration(secs: u64) -> String {
    if secs > 0 {
        fmt_time(secs as f64)
    } else {
        "–:––".to_string()
    }
}

/// Rows for a list of not-necessarily-downloaded tracks (artist and album pages).
fn spec_rows(
    app: &mut App,
    area: Rect,
    tracks: &[SpotifyTrackSpec],
    range: std::ops::Range<usize>,
    shared_cover: Option<&str>,
    show_album: bool,
) -> Vec<ListItem<'static>> {
    let t = app.theme;
    let offset = range.start;
    tracks[range]
        .iter()
        .enumerate()
        .map(|(k, tr)| {
            let i = offset + k;
            let mut row = Row::new(&t, tr.title.clone());
            row.thumb = shared_cover
                .or(tr.cover_url.as_deref())
                .and_then(|u| app.thumbs.get(&format!("url:{u}")))
                .cloned();
            row.lead = (format!("{:>2}", i + 1), fg(t.dim));
            row.artist = tr.artist.clone();
            if show_album {
                row.album = tr.album.clone();
            }
            if let Some(st) = app.song_streams_for(&tr.title, &tr.artist, None) {
                let exact = area.width >= 76;
                let lbl = streams::fmt_row_plays(&st, exact);
                if !lbl.is_empty() {
                    let style = match st.source {
                        streams::StreamSource::Spotify => fg(t.dim),
                        streams::StreamSource::YouTubeMusic => fg(t.faint),
                    };
                    row.plays = (lbl, style);
                }
            }
            row.right = (duration(tr.duration_sec), fg(t.dim));
            if app.is_saved(&tr.title, &tr.artist, tr.duration_sec) {
                row.badge = ("* saved".into(), fg(t.accent));
            }
            row.queue_next = Some(QueueNextTarget::Job(Box::new(Job::from_spec(tr, shared_cover))));
            row.build(&t, area, second_line(area, offset, i), app.mouse_pos, &mut app.hits, &mut app.art)
        })
        .collect()
}

fn release_rows(
    app: &mut App,
    area: Rect,
    albums: &[AlbumSummary],
    range: std::ops::Range<usize>,
) -> Vec<ListItem<'static>> {
    let t = app.theme;
    let offset = range.start;
    albums[range]
        .iter()
        .enumerate()
        .map(|(k, al)| {
            let i = offset + k;
            let mut row = Row::new(&t, al.title.clone());
            row.title_album_id = Some(al.id);
            row.thumb = al
                .cover_url
                .as_ref()
                .and_then(|u| app.thumbs.get(&format!("url:{u}")))
                .cloned();
            row.artist = al.artist.clone();
            let mut meta = Vec::new();
            if !al.release_year.is_empty() {
                meta.push(al.release_year.clone());
            }
            if al.track_count > 0 {
                let unit = if al.track_count == 1 { "track" } else { "tracks" };
                meta.push(format!("{} {unit}", al.track_count));
            }
            row.meta = meta.join(" · ");
            let color = match al.record_type.as_str() {
                "ep" => t.warm,
                "single" => t.accent,
                _ => t.gold,
            };
            row.right = (al.type_badge().to_string(), fg(color));
            row.build(&t, area, second_line(area, offset, i), app.mouse_pos, &mut app.hits, &mut app.art)
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Frame
// ---------------------------------------------------------------------------

pub fn draw(f: &mut Frame, app: &mut App) {
    app.hits = HitAreas::default();
    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(10),
            Constraint::Length(4),
        ])
        .split(f.area());

    header(f, app, outer[0]);

    if matches!(app.view, View::Cinema) {
        app.hits.track_list = outer[1];
        cinema_view(f, app, outer[1]);
    } else {
        let side_w = match outer[1].width {
            180.. => 42,
            140.. => 36,
            96.. => 28,
            _ => 22,
        };
        let body = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(side_w), Constraint::Min(30)])
            .split(outer[1]);
        sidebar(f, app, body[0]);

        let queue_drawer_on = app.show_queue_pane && !matches!(app.view, View::Queue | View::Cinema);
        let lyrics_on = !queue_drawer_on
            && app.show_lyrics_pane
            && app.player.current_file.is_some()
            && !matches!(app.view, View::Settings | View::Stats)
            && !(matches!(app.view, View::Visualizer) && body[1].width < 110);
        let (main, right_pane) = if queue_drawer_on {
            if body[1].width >= 84 {
                let q_w = match body[1].width {
                    150.. => 44,
                    115.. => 40,
                    _ => 34,
                };
                let c = Layout::default()
                    .direction(Direction::Horizontal)
                    .constraints([Constraint::Min(38), Constraint::Length(q_w)])
                    .split(body[1]);
                (c[0], Some((c[1], true)))
            } else {
                let r = Layout::default()
                    .direction(Direction::Vertical)
                    .constraints([Constraint::Percentage(55), Constraint::Percentage(45)])
                    .split(body[1]);
                (r[0], Some((r[1], true)))
            }
        } else if !lyrics_on {
            (body[1], None)
        } else if body[1].width >= 84 {
            let c = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Percentage(56), Constraint::Percentage(44)])
                .split(body[1]);
            (c[0], Some((c[1], false)))
        } else {
            let r = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Percentage(58), Constraint::Percentage(42)])
                .split(body[1]);
            (r[0], Some((r[1], false)))
        };

        app.hits.track_list = main;
        if matches!(app.input_mode, InputMode::AddToPlaylist(_)) {
            playlist_picker(f, app, main);
        } else if matches!(app.input_mode, InputMode::SearchResults)
            || matches!(app.view, View::Search)
        {
            search_view(f, app, main);
        } else {
            match app.view {
                View::Queue => {
                    app.hits.track_list = Rect::default();
                    queue_view(f, app, main, false);
                }
                View::Stats => stats_view(f, app, main),
                View::Artist => artist_view(f, app, main),
                View::Album => album_view(f, app, main),
                View::Visualizer => visualizer_view(f, app, main),
                View::Settings => settings_view(f, app, main),
                _ => library_view(f, app, main),
            }
        }

        if let Some((area, is_queue)) = right_pane {
            if is_queue {
                queue_view(f, app, area, true);
            } else {
                lyrics_view(f, app, area);
            }
        }
    }
    player_bar(f, app, outer[2]);

    if app.show_downloads_menu {
        downloads_menu(f, app, outer[0]);
    }
    input_modal(f, app);
    command_palette(f, app);
    genius_popup(f, app);
    help_popup(f, app);

    if app.lib.censor {
        // What the user is typing stays readable.
        app.censor
            .scrub(f.buffer_mut(), &[app.hits.search_box, app.hits.modal]);
    }
    quiet_links(f, app);
    let covered: Vec<Rect> = [app.hits.dl_dropdown, app.hits.modal, app.hits.popup_rect]
        .into_iter()
        .filter(|r| !r.is_empty())
        .collect();
    app.art.flush(f, &covered);
}

/// Links are drawn underlined; keep the underline only on the one under the
/// pointer, so lists read as text instead of a wall of links.
fn quiet_links(f: &mut Frame, app: &App) {
    let (mx, my) = app.mouse_pos;
    let h = &app.hits;
    let hovered = h
        .artist_links
        .iter()
        .map(|l| l.0)
        .chain(h.album_links.iter().map(|l| l.0))
        .chain(h.album_id_links.iter().map(|l| l.0))
        .chain(h.track_album_links.iter().map(|l| l.0))
        .find(|r| rect_contains(*r, mx, my));
    let buf = f.buffer_mut();
    let area = buf.area;
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            if hovered.is_some_and(|r| rect_contains(r, x, y)) {
                continue;
            }
            let cell = &mut buf[(x, y)];
            if cell.modifier.contains(Modifier::UNDERLINED) {
                cell.modifier.remove(Modifier::UNDERLINED);
            }
        }
    }
}

fn header(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    let searching = matches!(app.input_mode, InputMode::Search);
    let row = Rect::new(area.x + 1, area.y, area.width.saturating_sub(2), 1);

    let home = matches!(
        app.view,
        View::AllTracks | View::Liked | View::Queue | View::Playlist(_)
    );
    let mut x = row.x + 1;
    x += button(
        f,
        &mut app.hits.buttons,
        x,
        row.y,
        " itmp ",
        if home { bold(t.accent).bg(t.select) } else { bold(t.accent) },
        ButtonAction::Home,
    ) + 2;

    let dl_count = app.jobs.len() + app.active_job.is_some() as usize;
    let dl_label = if dl_count > 0 {
        format!(" ↓ {dl_count} ")
    } else {
        " ↓ ".to_string()
    };
    let eq_dsp_label = if let Some(fx) = app.lib.dsp.badge() {
        format!(" FX · {} ", fit(&fx, 14))
    } else if app.lib.eq.is_active() {
        format!(" EQ · {} ", app.lib.eq.active_preset_name())
    } else {
        " EQ & Viz ".to_string()
    };
    let eq_dsp_active = app.lib.eq.is_active() || app.lib.dsp.is_active();
    let mut buttons = Vec::new();
    if row.width >= 104 {
        buttons.push((
            " Stats ".to_string(),
            pill(&t, matches!(app.view, View::Stats), t.accent),
            ButtonAction::OpenStats,
        ));
    }
    buttons.extend([
        (
            " Cinema ".to_string(),
            pill(&t, matches!(app.view, View::Cinema), t.gold),
            ButtonAction::OpenCinema,
        ),
        (
            eq_dsp_label,
            if matches!(app.view, View::Visualizer) {
                pill(&t, true, t.accent)
            } else if eq_dsp_active {
                fg(t.accent)
            } else {
                pill(&t, false, t.accent)
            },
            ButtonAction::OpenVisualizer,
        ),
        (
            " Settings ".to_string(),
            pill(&t, matches!(app.view, View::Settings), t.warm),
            ButtonAction::Settings,
        ),
        (
            dl_label,
            if app.show_downloads_menu {
                pill(&t, true, t.gold)
            } else if dl_count > 0 {
                bold(t.gold)
            } else {
                fg(t.dim)
            },
            ButtonAction::ToggleDownloads,
        ),
    ]);
    let total: u16 = buttons.iter().map(|(l, _, _)| width(l) as u16 + 1).sum();
    let mut bx = row.right().saturating_sub(total).max(x);
    // The search field stays a comfortable width instead of spanning the whole bar.
    let search_w = bx.saturating_sub(x + 2).min(72);
    app.hits.search_box = Rect::new(x, row.y, search_w, 1);
    for (label, style, action) in buttons {
        let lw = width(&label) as u16;
        if bx.saturating_add(lw) > row.right() {
            break;
        }
        let w = button(f, &mut app.hits.buttons, bx, row.y, &label, style, action);
        if matches!(action, ButtonAction::ToggleDownloads) {
            app.hits.dl_btn = Rect::new(bx, row.y, w, 1);
        }
        bx = bx.saturating_add(w + 1);
    }

    let sw = app.hits.search_box.width as usize;
    let (text, style) = if searching {
        let shown: String = {
            // Keep the end of a long query (or pasted URL) visible.
            let n = app.input_buf.chars().count();
            app.input_buf.chars().skip(n.saturating_sub(sw.saturating_sub(5))).collect()
        };
        (format!(" / {shown}|"), bold(t.bright))
    } else if !app.last_search_query.is_empty() && matches!(app.view, View::Search) {
        (format!(" / {}", app.last_search_query), fg(t.text))
    } else {
        (
            " /  Search, or paste a link".to_string(),
            fg(t.faint),
        )
    };
    f.render_widget(
        Paragraph::new(fit(&text, sw)).style(style.bg(t.panel)),
        app.hits.search_box,
    );
}

fn sidebar(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    // The art box is square: two columns per row.
    let has_cover = app
        .player
        .current_file
        .clone()
        .or_else(|| app.selected_track())
        .and_then(|f| app.cover_path_for(&f))
        .is_some();
    let art_h = if has_cover {
        (area.width.saturating_sub(2) / 2 + 2).min(area.height.saturating_sub(9))
    } else {
        0
    };
    let parts = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(8), Constraint::Length(art_h)])
        .split(area);

    app.hits.sidebar = parts[0];
    let w = parts[0].width.saturating_sub(5) as usize;
    let items: Vec<ListItem> = app
        .sidebar_rows()
        .into_iter()
        .map(|(label, entry)| {
            if matches!(entry, SidebarEntry::Artist(_)) {
                let fitted = fit(&label, w);
                let trimmed = fitted.trim_start();
                let pad_len = fitted.len() - trimmed.len();
                return ListItem::new(Line::from(vec![
                    Span::raw(fitted[..pad_len].to_string()),
                    Span::styled(
                        trimmed.to_string(),
                        fg(t.warm).add_modifier(Modifier::UNDERLINED),
                    ),
                ]));
            }
            let style = match entry {
                SidebarEntry::Header => bold(t.faint),
                SidebarEntry::Stats => {
                    if matches!(app.view, View::Stats) {
                        bold(t.accent)
                    } else {
                        fg(t.gold)
                    }
                }
                SidebarEntry::Artist(_) => fg(t.warm).add_modifier(Modifier::UNDERLINED),
                SidebarEntry::NewPlaylist => fg(t.accent),
                _ => fg(t.text),
            };
            ListItem::new(Span::styled(fit(&label, w), style))
        })
        .collect();
    let focused = app.focus == Focus::Sidebar;
    let widget = list(&t, items, panel_fx(app, "Library", focused));
    f.render_stateful_widget(widget, parts[0], &mut app.sidebar_state);

    if has_cover && parts[1].height >= 6 {
        let cur_entry = app.current_track_entry().cloned();
        let album = cur_entry
            .as_ref()
            .map(|e| e.album.clone())
            .unwrap_or_default();
        let art = inner(parts[1]);
        let (prefix, fitted) = if app.lib.effects.vinyl_spin && app.pb.active {
            const SPIN: [&str; 4] = ["|", "/", "-", "\\"];
            let frame = if app.pb.paused {
                0
            } else {
                ((app.viz.phase * 1.4 * app.lib.tune.speed as f32) as usize) % SPIN.len()
            };
            let fitted = fit(&album, art.width.saturating_sub(4) as usize);
            if fitted.is_empty() {
                (format!("{} ", SPIN[frame]), "vinyl".to_string())
            } else {
                (format!("{} ", SPIN[frame]), fitted)
            }
        } else {
            (String::new(), fit(&album, art.width.saturating_sub(2) as usize))
        };
        let mut block = panel_fx(app, "", false);
        if !fitted.is_empty() {
            let has_link = cur_entry.is_some() && !album.is_empty();
            let link_x = parts[1].x + 2 + width(&prefix) as u16;
            let link_r = Rect::new(link_x, parts[1].y, width(&fitted) as u16, 1);
            let mut st = fg(t.dim);
            if has_link {
                st = if rect_contains(link_r, app.mouse_pos.0, app.mouse_pos.1) {
                    fg(t.bright).add_modifier(Modifier::UNDERLINED)
                } else {
                    fg(t.dim).add_modifier(Modifier::UNDERLINED)
                };
                if let Some(ref e) = cur_entry {
                    app.hits.track_album_links.push((
                        link_r,
                        clean_artist_name(&e.artist),
                        e.title.clone(),
                        e.album.clone(),
                    ));
                }
            }
            block = block.title(Line::from(vec![
                Span::styled(format!(" {prefix}"), fg(t.dim)),
                Span::styled(fitted, st),
                Span::raw(" "),
            ]));
        }
        let file = app.player.current_file.clone().or_else(|| app.selected_track());
        match file.and_then(|f| app.cover_path_for(&f)) {
            Some(path) => {
                f.render_widget(block, parts[1]);
                app.art.queue(path, art);
            }
            None => empty_state(f, &t, parts[1], block, "itmp", "No cover"),
        }
    }
}

fn playlist_picker(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    let items: Vec<ListItem> = app
        .lib
        .playlists
        .iter()
        .map(|p| ListItem::new(format!("{}  ({})", p.name, p.tracks.len())))
        .collect();
    let widget = list(&t, items, panel(&t, "Add to playlist · Enter select · Esc cancel", true));
    f.render_stateful_widget(widget, area, &mut app.playlist_pick_state);
}

fn library_view(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    let name = match &app.view {
        View::AllTracks => "All Tracks".to_string(),
        View::Liked => "Liked Songs".to_string(),
        View::Queue => "Up Next".to_string(),
        View::Playlist(i) => app
            .lib
            .playlists
            .get(*i)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "Playlist".into()),
        _ => "Tracks".to_string(),
    };
    let focused = app.focus == Focus::Main;
    let filtering = matches!(app.input_mode, InputMode::LibraryFilter);
    let sortable = matches!(app.view, View::AllTracks | View::Liked);
    let queue_view = matches!(app.view, View::Queue);

    // Compact 1-row QoL toolbar above the track list: live filter, sort, jump-to-playing, clear queue
    let (toolbar, list_area) = if area.height >= 7 {
        let split = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Min(5)])
            .split(area);
        (Some(split[0]), split[1])
    } else {
        (None, area)
    };
    app.hits.track_list = list_area;

    if let Some(bar) = toolbar {
        let mut defs: Vec<(String, Style, Option<ButtonAction>)> = Vec::new();
        if filtering {
            let shown = fit(&app.library_filter, 22);
            defs.push((
                format!(" Filter: {shown}| "),
                pill(&t, true, t.accent),
                Some(ButtonAction::StartLibraryFilter),
            ));
            defs.push((
                " x ".into(),
                pill(&t, false, t.red),
                Some(ButtonAction::ClearLibraryFilter),
            ));
        } else if !app.library_filter.is_empty() {
            defs.push((
                format!(" Filter: {} ", fit(&app.library_filter, 18)),
                pill(&t, true, t.gold),
                Some(ButtonAction::StartLibraryFilter),
            ));
            defs.push((
                " x ".into(),
                pill(&t, false, t.red),
                Some(ButtonAction::ClearLibraryFilter),
            ));
        } else {
            defs.push((
                " F Filter ".into(),
                pill(&t, false, t.dim),
                Some(ButtonAction::StartLibraryFilter),
            ));
        }
        if sortable {
            defs.push((
                format!(" Sort: {} ", app.lib.sort_order.label()),
                pill(&t, app.lib.sort_order != crate::qol::SortOrder::LikedFirst, t.accent),
                Some(ButtonAction::CycleSort),
            ));
        }
        if app.player.current_file.is_some() {
            defs.push((
                " ● Playing ".into(),
                pill(&t, false, t.gold),
                Some(ButtonAction::JumpToPlaying),
            ));
        }
        if queue_view && !app.queue.is_empty() {
            defs.push((
                format!(" Clear Q ({}) ", app.queue.len()),
                pill(&t, false, t.warm),
                Some(ButtonAction::ClearQueue),
            ));
        }
        button_row(f, &mut app.hits.buttons, bar, defs);
    }

    let title = if !app.library_filter.is_empty() {
        format!("{name} · {} matching", app.track_list.len())
    } else {
        format!("{name} · {}", app.track_list.len())
    };
    let block = panel_fx(app, title, focused);
    if app.track_list.is_empty() {
        if !app.library_filter.is_empty() {
            empty_state(
                f,
                &t,
                list_area,
                block,
                "No tracks match filter",
                "Press Esc to clear the filter or edit your query",
            );
        } else {
            empty_state(
                f,
                &t,
                list_area,
                block,
                "Nothing here yet",
                "Press / to search and download music",
            );
        }
        return;
    }

    let range = window(&mut app.track_state, app.track_list.len(), list_area);
    let offset = range.start;
    let show_plays = app.lib.sort_order == crate::qol::SortOrder::MostPlayed;
    let files = app.track_list[range.clone()].to_vec();
    let items: Vec<ListItem> = files
        .iter()
        .enumerate()
        .filter_map(|(k, file)| {
            let i = offset + k;
            let e = app.lib.entries.get(file)?.clone();
            let playing = app.player.current_file.as_deref() == Some(file.as_str());
            let mut row = Row::new(&t, e.title.clone());
            // Pictures are only decoded for rows that end up on screen.
            if second_line(list_area, offset, i).is_some() {
                row.thumb = app.cover_path_for(file);
            }
            row.lead = if playing {
                let icon = if app.pb.paused { "||" } else { ">" };
                (format!(" {icon}"), bold(t.accent))
            } else if queue_view && i < app.queue.len() {
                (format!("{:>2}", i + 1), bold(t.gold))
            } else {
                (format!("{:>2}", i + 1), fg(t.faint))
            };
            if playing {
                row.title_color = t.accent;
            }
            row.artist = clean_artist_name(&e.artist);
            row.album = e.album.clone();
            if row.artist.is_empty() {
                row.meta = "unknown artist".into();
            }
            if let Some(st) = app.song_streams_for(&e.title, &e.artist, e.source_id.as_deref()) {
                let exact = list_area.width >= 88;
                let lbl = streams::fmt_row_plays(&st, exact);
                if !lbl.is_empty() {
                    let style = if playing {
                        fg(t.text)
                    } else if st.source == streams::StreamSource::Spotify {
                        fg(t.dim)
                    } else {
                        fg(t.faint)
                    };
                    row.plays = (lbl, style);
                }
            }
            row.right = (duration(e.duration_sec), fg(t.dim));
            let mut badge = String::new();
            if show_plays && e.play_count > 0 {
                let secs = app.stats.track_listened_secs(&e, app.active_session.as_ref());
                if secs >= 60.0 {
                    badge.push_str(&format!("{}× · {} ", e.play_count, stats::fmt_listen_duration(secs)));
                } else {
                    badge.push_str(&format!("{}× ", e.play_count));
                }
            }
            if queue_view && i < app.queue.len() {
                badge.push_str("queued ");
            }
            if e.liked {
                badge.push('♥');
            }
            row.badge = (badge, fg(t.gold));
            row.queue_next = Some(QueueNextTarget::File(file.clone()));
            Some(row.build(&t, list_area, second_line(list_area, offset, i), app.mouse_pos, &mut app.hits, &mut app.art))
        })
        .collect();
    render_window(f, &t, items, block, list_area, &app.track_state, range);
}

enum QueueVisualItem {
    Spacer,
    HeaderNowPlaying,
    HeaderNextInQueue,
    HeaderNextFrom(String),
    TrackRow {
        sel_idx: usize,
        display_num: usize,
        target: QueueRowTarget,
        file: Option<String>,
        title: String,
        artist: String,
        album: String,
        duration_sec: u64,
        liked: bool,
        is_now_playing: bool,
        removable: Option<ButtonAction>,
        queue_next: Option<QueueNextTarget>,
        dragging: bool,
    },
}

impl QueueVisualItem {
    fn height(&self) -> usize {
        match self {
            QueueVisualItem::TrackRow { .. } => 2,
            _ => 1,
        }
    }
}

fn queue_eq_glyph(app: &App) -> &'static str {
    if !app.pb.active || app.pb.paused {
        return "❚❚ ";
    }
    const FRAMES: [&str; 6] = ["▂▆▄", "▅▂█", "▄█▃", "▇▃▅", "▃▅▇", "▆▄▂"];
    let speed = 3.2 + app.viz.bass as f32 * 4.0;
    let idx = ((app.viz.phase * speed) as usize) % FRAMES.len();
    FRAMES[idx]
}

fn queue_view(f: &mut Frame, app: &mut App, area: Rect, is_drawer: bool) {
    let t = app.theme;
    let focused = if is_drawer {
        app.focus == Focus::QueuePane
    } else {
        app.focus == Focus::Main
    };
    app.hits.queue_area = area;
    f.render_widget(panel_fx(app, "", focused), area);

    let box_in = inner(area);
    if box_in.width < 18 || box_in.height < 5 {
        return;
    }

    // -----------------------------------------------------------------------
    // 1. Spotify Header Tab Bar:  Queue    Recently played                  ×
    //                             ━━━━━──────────────────────────────────────
    // -----------------------------------------------------------------------
    let tab_y = box_in.y;
    let rule_y = box_in.y + 1;
    let mouse = app.mouse_pos;

    let tab1_label = "Queue";
    let tab2_label = if box_in.width >= 30 {
        "Recently played"
    } else {
        "Recent"
    };
    let tab1_x = box_in.x + 2;
    let tab1_w = width(tab1_label) as u16;
    let tab1_r = Rect::new(tab1_x, tab_y, tab1_w, 1);

    let tab2_x = tab1_x + tab1_w + 3;
    let tab2_w = width(tab2_label) as u16;
    let tab2_r = Rect::new(tab2_x, tab_y, tab2_w, 1);

    let tab1_active = app.queue_tab == QueueTab::Queue;
    let tab2_active = app.queue_tab == QueueTab::RecentlyPlayed;
    let tab1_hover = rect_contains(tab1_r, mouse.0, mouse.1);
    let tab2_hover = rect_contains(tab2_r, mouse.0, mouse.1);

    let tab1_style = if tab1_active {
        bold(t.bright)
    } else if tab1_hover {
        bold(t.text)
    } else {
        fg(t.dim)
    };
    let tab2_style = if tab2_active {
        bold(t.bright)
    } else if tab2_hover {
        bold(t.text)
    } else {
        fg(t.dim)
    };

    f.render_widget(Paragraph::new(Span::styled(tab1_label, tab1_style)), tab1_r);
    app.hits.buttons.push((tab1_r, ButtonAction::QueueTab(QueueTab::Queue)));

    if tab2_r.right() <= box_in.right().saturating_sub(if is_drawer { 4 } else { 1 }) {
        f.render_widget(Paragraph::new(Span::styled(tab2_label, tab2_style)), tab2_r);
        app.hits
            .buttons
            .push((tab2_r, ButtonAction::QueueTab(QueueTab::RecentlyPlayed)));
    }

    if is_drawer {
        let close_r = Rect::new(box_in.right().saturating_sub(4), tab_y, 3, 1);
        let close_hover = rect_contains(close_r, mouse.0, mouse.1);
        let close_style = if close_hover {
            bold(t.bright).bg(t.select)
        } else {
            fg(t.dim)
        };
        f.render_widget(Paragraph::new(Span::styled(" × ", close_style)), close_r);
        app.hits.buttons.push((close_r, ButtonAction::CloseQueuePane));
    }

    // Active tab underline (Spotify signature accent bar on subtle divider)
    let (u_start, u_end) = if tab1_active {
        (tab1_r.x, tab1_r.right())
    } else {
        (tab2_r.x, tab2_r.right().min(box_in.right()))
    };
    let mut rule_spans: Vec<Span<'static>> = Vec::with_capacity(box_in.width as usize);
    let mut cur_x = box_in.x;
    if u_start > cur_x {
        rule_spans.push(Span::styled("─".repeat((u_start - cur_x) as usize), fg(t.faint)));
        cur_x = u_start;
    }
    if u_end > cur_x {
        rule_spans.push(Span::styled("━".repeat((u_end - cur_x) as usize), bold(t.accent)));
        cur_x = u_end;
    }
    if box_in.right() > cur_x {
        rule_spans.push(Span::styled(
            "─".repeat((box_in.right() - cur_x) as usize),
            fg(t.faint),
        ));
    }
    f.render_widget(
        Paragraph::new(Line::from(rule_spans)),
        Rect::new(box_in.x, rule_y, box_in.width, 1),
    );

    // -----------------------------------------------------------------------
    // 2. Build Spotify Queue Items
    // -----------------------------------------------------------------------
    let body = Rect::new(
        box_in.x,
        box_in.y + 2,
        box_in.width,
        box_in.height.saturating_sub(2),
    );
    if body.height == 0 {
        return;
    }

    let mut items: Vec<QueueVisualItem> = Vec::new();
    let mut sel_counter = 0usize;
    let mut num_counter = 1usize;

    match app.queue_tab {
        QueueTab::Queue => {
            items.push(QueueVisualItem::Spacer);

            let has_now = app
                .player
                .current_file
                .as_ref()
                .is_some_and(|f| app.lib.entries.contains_key(f));

            if let Some(cur_file) = app
                .player
                .current_file
                .clone()
                .filter(|f| app.lib.entries.contains_key(f))
            {
                if let Some(e) = app.lib.entries.get(&cur_file) {
                    items.push(QueueVisualItem::HeaderNowPlaying);
                    items.push(QueueVisualItem::TrackRow {
                        sel_idx: sel_counter,
                        display_num: num_counter,
                        target: QueueRowTarget::NowPlaying(cur_file.clone()),
                        file: Some(cur_file),
                        title: e.title.clone(),
                        artist: clean_artist_name(&e.artist),
                        album: e.album.clone(),
                        duration_sec: e.duration_sec,
                        liked: e.liked,
                        is_now_playing: true,
                        removable: None,
                        queue_next: None,
                        dragging: false,
                    });
                    sel_counter += 1;
                    num_counter += 1;
                }
            }

            let manual_items: Vec<(usize, String)> = app
                .queue
                .iter()
                .enumerate()
                .filter(|(_, f)| app.lib.entries.contains_key(*f))
                .map(|(i, f)| (i, f.clone()))
                .collect();

            if !manual_items.is_empty() {
                if has_now {
                    items.push(QueueVisualItem::Spacer);
                }
                items.push(QueueVisualItem::HeaderNextInQueue);
                for (q_idx, fname) in manual_items {
                    if let Some(e) = app.lib.entries.get(&fname) {
                        let dragging = app.queue_drag.is_some_and(|d| {
                            d.section == QueueSectionKind::Manual && d.index == q_idx
                        });
                        items.push(QueueVisualItem::TrackRow {
                            sel_idx: sel_counter,
                            display_num: num_counter,
                            target: QueueRowTarget::Manual(q_idx),
                            file: Some(fname),
                            title: e.title.clone(),
                            artist: clean_artist_name(&e.artist),
                            album: e.album.clone(),
                            duration_sec: e.duration_sec,
                            liked: e.liked,
                            is_now_playing: false,
                            removable: Some(ButtonAction::RemoveManualQueue(q_idx)),
                            queue_next: None,
                            dragging,
                        });
                        sel_counter += 1;
                        num_counter += 1;
                    }
                }
            }

            let upcoming_items: Vec<(usize, String)> = app
                .upcoming
                .iter()
                .enumerate()
                .filter(|(_, f)| app.lib.entries.contains_key(*f))
                .map(|(i, f)| (i, f.clone()))
                .collect();

            if !upcoming_items.is_empty() {
                if has_now || !app.queue.is_empty() {
                    items.push(QueueVisualItem::Spacer);
                }
                items.push(QueueVisualItem::HeaderNextFrom(
                    app.play_context_source.label(),
                ));
                for (u_idx, fname) in upcoming_items {
                    if let Some(e) = app.lib.entries.get(&fname) {
                        let dragging = app.queue_drag.is_some_and(|d| {
                            d.section == QueueSectionKind::Upcoming && d.index == u_idx
                        });
                        items.push(QueueVisualItem::TrackRow {
                            sel_idx: sel_counter,
                            display_num: num_counter,
                            target: QueueRowTarget::Upcoming(u_idx),
                            file: Some(fname),
                            title: e.title.clone(),
                            artist: clean_artist_name(&e.artist),
                            album: e.album.clone(),
                            duration_sec: e.duration_sec,
                            liked: e.liked,
                            is_now_playing: false,
                            removable: Some(ButtonAction::RemoveUpcoming(u_idx)),
                            queue_next: None,
                            dragging,
                        });
                        sel_counter += 1;
                        num_counter += 1;
                    }
                }
            }
        }
        QueueTab::RecentlyPlayed => {
            items.push(QueueVisualItem::Spacer);
            for rec in app.recent_queue_entries() {
                let liked = rec
                    .file
                    .as_ref()
                    .and_then(|f| app.lib.entries.get(f))
                    .map(|e| e.liked)
                    .unwrap_or(false);
                let q_target = match rec
                    .file
                    .as_ref()
                    .filter(|f| app.lib.entries.contains_key(*f))
                {
                    Some(f) => QueueNextTarget::File(f.clone()),
                    None => QueueNextTarget::Job(Box::new(Job {
                        source: "audiosearch:".into(),
                        title: rec.title.clone(),
                        artist: rec.artist.clone(),
                        album: rec.album.clone(),
                        duration_sec: rec.duration_sec,
                        ..Job::default()
                    })),
                };
                items.push(QueueVisualItem::TrackRow {
                    sel_idx: sel_counter,
                    display_num: num_counter,
                    target: QueueRowTarget::Recent(rec.clone()),
                    file: rec.file,
                    title: rec.title,
                    artist: clean_artist_name(&rec.artist),
                    album: rec.album,
                    duration_sec: rec.duration_sec,
                    liked,
                    is_now_playing: false,
                    removable: None,
                    queue_next: Some(q_target),
                    dragging: false,
                });
                sel_counter += 1;
                num_counter += 1;
            }
        }
    }

    if sel_counter == 0 {
        let (headline, hint) = match app.queue_tab {
            QueueTab::Queue => (
                "Add to your queue",
                "Press Q on any track to add it to Next in queue, or Enter to play",
            ),
            QueueTab::RecentlyPlayed => (
                "No recently played tracks yet",
                "Tracks you listen to will appear here",
            ),
        };
        let pad = body.height.saturating_sub(4) / 2;
        let mut lines: Vec<Line> = (0..pad).map(|_| Line::from("")).collect();
        lines.push(Line::from(Span::styled(headline, bold(t.bright))));
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(hint, fg(t.dim))));
        f.render_widget(
            Paragraph::new(lines)
                .alignment(Alignment::Center)
                .wrap(Wrap { trim: true }),
            body,
        );
        return;
    }

    // Clamp selection
    if let Some(sel) = app.queue_selected {
        if sel >= sel_counter {
            app.queue_selected = Some(sel_counter - 1);
        }
    }

    // Compute virtual vertical offsets
    let mut offsets: Vec<usize> = Vec::with_capacity(items.len());
    let mut total_h = 0usize;
    for item in &items {
        offsets.push(total_h);
        total_h += item.height();
    }

    let view_h = body.height as usize;
    let max_scroll = total_h.saturating_sub(view_h);

    // Follow keyboard selection without fighting mouse scroll
    if app.queue_scroll_to_sel {
        if let Some(sel) = app.queue_selected {
            if let Some((idx, item)) = items
                .iter()
                .enumerate()
                .find(|(_, it)| matches!(it, QueueVisualItem::TrackRow { sel_idx, .. } if *sel_idx == sel))
            {
                let top = offsets[idx];
                let bottom = top + item.height();
                // Keep the section header directly above the first track of a section visible
                let keep_top = if idx > 0
                    && matches!(
                        items[idx - 1],
                        QueueVisualItem::HeaderNowPlaying
                            | QueueVisualItem::HeaderNextInQueue
                            | QueueVisualItem::HeaderNextFrom(_)
                    ) {
                    offsets[idx - 1]
                } else {
                    top
                };
                if keep_top < app.queue_scroll {
                    app.queue_scroll = keep_top;
                } else if bottom > app.queue_scroll + view_h {
                    app.queue_scroll = bottom.saturating_sub(view_h);
                }
            }
        }
        app.queue_scroll_to_sel = false;
    }
    app.queue_scroll = app.queue_scroll.min(max_scroll);

    let scroll = app.queue_scroll;
    let has_scrollbar = total_h > view_h;
    let content_w = if has_scrollbar {
        body.width.saturating_sub(1)
    } else {
        body.width
    };
    let wide = !is_drawer && content_w >= 72;
    let playing_now = app.pb.active && !app.pb.paused;
    let eq_glyph = queue_eq_glyph(app);

    // -----------------------------------------------------------------------
    // 3. Render Visible Virtual Rows
    // -----------------------------------------------------------------------
    for (item_i, item) in items.into_iter().enumerate() {
        let vy = offsets[item_i];
        let vh = item.height();
        if vy + vh <= scroll || vy >= scroll + view_h {
            continue;
        }

        match item {
            QueueVisualItem::Spacer => {}
            QueueVisualItem::HeaderNowPlaying => {
                let sy = body.y + (vy - scroll) as u16;
                f.render_widget(
                    Paragraph::new(Span::styled("Now playing", bold(t.bright))),
                    Rect::new(body.x + 2, sy, content_w.saturating_sub(3), 1),
                );
            }
            QueueVisualItem::HeaderNextInQueue => {
                let sy = body.y + (vy - scroll) as u16;
                let clear_label = " Clear queue ";
                let clear_w = width(clear_label) as u16;
                let clear_x = body.x + content_w.saturating_sub(clear_w + 1);
                let title_w = clear_x.saturating_sub(body.x + 3) as usize;
                f.render_widget(
                    Paragraph::new(Span::styled(fit("Next in queue", title_w), bold(t.bright))),
                    Rect::new(body.x + 2, sy, title_w as u16, 1),
                );
                if clear_x > body.x + 14 {
                    let clear_r = Rect::new(clear_x, sy, clear_w, 1);
                    let hovered = rect_contains(clear_r, mouse.0, mouse.1);
                    let clear_style = if hovered {
                        Style::default()
                            .fg(t.bg)
                            .bg(t.bright)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(t.text).bg(t.panel)
                    };
                    f.render_widget(Paragraph::new(Span::styled(clear_label, clear_style)), clear_r);
                    app.hits.buttons.push((clear_r, ButtonAction::ClearQueue));
                }
            }
            QueueVisualItem::HeaderNextFrom(source) => {
                let sy = body.y + (vy - scroll) as u16;
                let prefix = "Next from: ";
                let prefix_w = width(prefix) as u16;
                let avail = content_w.saturating_sub(prefix_w + 3) as usize;
                let src_shown = fit(&source, avail);
                let src_w = width(&src_shown) as u16;
                let src_r = Rect::new(body.x + 2 + prefix_w, sy, src_w, 1);
                let src_hover = rect_contains(src_r, mouse.0, mouse.1);
                let mut src_style = bold(t.bright);
                if src_hover {
                    src_style = src_style.add_modifier(Modifier::UNDERLINED);
                }
                f.render_widget(
                    Paragraph::new(Line::from(vec![
                        Span::styled(prefix, bold(t.bright)),
                        Span::styled(src_shown, src_style),
                    ])),
                    Rect::new(body.x + 2, sy, content_w.saturating_sub(3), 1),
                );
                if src_w > 0 {
                    app.hits.buttons.push((src_r, ButtonAction::OpenPlayContext));
                }
            }
            QueueVisualItem::TrackRow {
                sel_idx,
                display_num,
                target,
                file,
                title,
                artist,
                album,
                duration_sec,
                liked,
                is_now_playing,
                removable,
                queue_next,
                dragging,
            } => {
                let line0_vis = vy >= scroll && vy < scroll + view_h;
                let line1_vis = vy + 1 >= scroll && vy + 1 < scroll + view_h;
                let y0 = if line0_vis {
                    Some(body.y + (vy - scroll) as u16)
                } else {
                    None
                };
                let y1 = if line1_vis {
                    Some(body.y + (vy + 1 - scroll) as u16)
                } else {
                    None
                };

                let top_y = y0.or(y1).unwrap();
                let row_h = (line0_vis as u16) + (line1_vis as u16);
                let row_r = Rect::new(body.x + 1, top_y, content_w.saturating_sub(2), row_h);
                let is_selected = app.queue_selected == Some(sel_idx);
                let is_hovered = rect_contains(row_r, mouse.0, mouse.1);
                let row_bg = if dragging || is_selected {
                    Some(t.select)
                } else if is_hovered {
                    Some(mix(t.bg, t.select, 0.52))
                } else {
                    None
                };

                if let Some(bg) = row_bg {
                    let fill = " ".repeat(row_r.width as usize);
                    let style = Style::default().bg(bg);
                    if let Some(y) = y0 {
                        f.render_widget(
                            Paragraph::new(Span::styled(fill.clone(), style)),
                            Rect::new(row_r.x, y, row_r.width, 1),
                        );
                    }
                    if let Some(y) = y1 {
                        f.render_widget(
                            Paragraph::new(Span::styled(fill, style)),
                            Rect::new(row_r.x, y, row_r.width, 1),
                        );
                    }
                }

                let with_bg = |mut s: Style| {
                    if let Some(bg) = row_bg {
                        s = s.bg(bg);
                    }
                    s
                };

                // Drag indicator bar on the left edge when actively dragging
                if dragging {
                    if let Some(y) = y0 {
                        f.render_widget(
                            Paragraph::new(Span::styled("┃", with_bg(bold(t.accent)))),
                            Rect::new(row_r.x, y, 1, 1),
                        );
                    }
                    if let Some(y) = y1 {
                        f.render_widget(
                            Paragraph::new(Span::styled("┃", with_bg(bold(t.accent)))),
                            Rect::new(row_r.x, y, 1, 1),
                        );
                    }
                }

                let cover_path = file.as_deref().and_then(|fnm| app.cover_path_for(fnm));
                let title_color = if is_now_playing { t.accent } else { t.bright };
                let dur_str = duration(duration_sec);

                if wide {
                    // Wide Spotify full-page Queue layout:
                    // [lead 4] [art 4] [2] [Title / Artist] [2] [Album] [2] [♥ 2] [dur 5] [× 3]
                    let lead_x = row_r.x + 1;
                    let art_x = lead_x + 4;
                    let text_x = art_x + 6;

                    let show_remove = (is_hovered || is_selected) && removable.is_some();
                    let rm_w: u16 = 3;
                    let dur_w: u16 = 6;
                    let heart_w: u16 = 3;
                    let right_total = rm_w + dur_w + heart_w;
                    let mid_total = row_r.right().saturating_sub(text_x + right_total) as usize;
                    let album_w = if mid_total >= 36 {
                        (mid_total * 34 / 100).clamp(12, 30)
                    } else {
                        0
                    };
                    let title_w = if album_w > 0 {
                        mid_total.saturating_sub(album_w + 2)
                    } else {
                        mid_total
                    };
                    let album_x = text_x + title_w as u16 + 2;
                    let heart_x = row_r.right().saturating_sub(right_total);
                    let dur_x = heart_x + heart_w;
                    let rm_x = dur_x + dur_w;

                    // Lead column: animated eq / number / hover play icon
                    if let Some(y) = y0 {
                        let lead_r = Rect::new(lead_x, y, 3, 1);
                        if is_hovered || is_selected {
                            let icon = if is_now_playing && playing_now {
                                " ❚❚"
                            } else {
                                " ▶ "
                            };
                            f.render_widget(
                                Paragraph::new(Span::styled(icon, with_bg(bold(title_color)))),
                                lead_r,
                            );
                            app.hits.buttons.push((lead_r, ButtonAction::PlayQueueRow(sel_idx)));
                        } else if is_now_playing {
                            f.render_widget(
                                Paragraph::new(Span::styled(eq_glyph, with_bg(bold(t.accent)))),
                                lead_r,
                            );
                        } else {
                            f.render_widget(
                                Paragraph::new(Span::styled(
                                    format!("{:>2} ", display_num),
                                    with_bg(fg(t.dim)),
                                )),
                                lead_r,
                            );
                        }
                    }

                    // 4x2 Album art thumbnail (only when both rows are inside the viewport)
                    if let (Some(path), Some(y), true) = (&cover_path, y0, line1_vis) {
                        app.art.queue(path.clone(), Rect::new(art_x, y, 4, 2));
                    } else {
                        if let Some(y) = y0 {
                            f.render_widget(
                                Paragraph::new(Span::styled(
                                    " ♪  ",
                                    Style::default().fg(t.faint).bg(t.panel),
                                )),
                                Rect::new(art_x, y, 4, 1),
                            );
                        }
                        if let Some(y) = y1 {
                            f.render_widget(
                                Paragraph::new(Span::styled("    ", Style::default().bg(t.panel))),
                                Rect::new(art_x, y, 4, 1),
                            );
                        }
                    }

                    // Line 0: Title, Album, Heart, Duration, Remove [x]
                    if let Some(y) = y0 {
                        let t_shown = fit(&title, title_w);
                        let t_w = width(&t_shown) as u16;
                        let mut t_style = with_bg(bold(title_color));
                        if is_now_playing {
                            let tr_r = Rect::new(text_x, y, t_w, 1);
                            t_style = if rect_contains(tr_r, mouse.0, mouse.1) {
                                with_bg(bold(t.gold).add_modifier(Modifier::UNDERLINED))
                            } else {
                                with_bg(bold(title_color).add_modifier(Modifier::UNDERLINED))
                            };
                            app.hits.track_album_links.push((
                                tr_r,
                                artist.clone(),
                                title.clone(),
                                album.clone(),
                            ));
                        }
                        f.render_widget(
                            Paragraph::new(Span::styled(t_shown, t_style)),
                            Rect::new(text_x, y, title_w as u16, 1),
                        );

                        if album_w > 0 && !album.is_empty() {
                            let al_shown = fit(&album, album_w);
                            let al_w = width(&al_shown) as u16;
                            let al_r = Rect::new(album_x, y, al_w, 1);
                            let al_style = if rect_contains(al_r, mouse.0, mouse.1) {
                                with_bg(fg(t.bright).add_modifier(Modifier::UNDERLINED))
                            } else {
                                with_bg(fg(t.dim).add_modifier(Modifier::UNDERLINED))
                            };
                            f.render_widget(Paragraph::new(Span::styled(al_shown, al_style)), al_r);
                            app.hits
                                .album_links
                                .push((al_r, artist.clone(), album.clone()));
                        }

                        if liked {
                            f.render_widget(
                                Paragraph::new(Span::styled(" ♥ ", with_bg(fg(t.accent)))),
                                Rect::new(heart_x, y, heart_w, 1),
                            );
                        }

                        f.render_widget(
                            Paragraph::new(Span::styled(
                                format!("{:>5} ", dur_str),
                                with_bg(fg(t.dim)),
                            )),
                            Rect::new(dur_x, y, dur_w, 1),
                        );

                        if show_remove {
                            if let Some(rm_act) = removable {
                                let rm_r = Rect::new(rm_x, y, rm_w, 1);
                                let rm_hover = rect_contains(rm_r, mouse.0, mouse.1);
                                let rm_style = if rm_hover {
                                    with_bg(bold(t.red))
                                } else {
                                    with_bg(fg(t.dim))
                                };
                                f.render_widget(Paragraph::new(Span::styled(" × ", rm_style)), rm_r);
                                app.hits.buttons.push((rm_r, rm_act));
                            }
                        } else if let Some(q_target) = queue_next {
                            let q_r = Rect::new(rm_x, y, rm_w, 1);
                            let q_hover = rect_contains(q_r, mouse.0, mouse.1);
                            let q_style = if q_hover {
                                with_bg(bold(t.accent))
                            } else {
                                with_bg(fg(t.dim))
                            };
                            f.render_widget(Paragraph::new(Span::styled(" ≡ ", q_style)), q_r);
                            app.hits.queue_next_btns.push((q_r, q_target));
                        }
                    }

                    // Line 1: Artist link
                    if let Some(y) = y1 {
                        let ar_text = if artist.is_empty() {
                            "Unknown artist".to_string()
                        } else {
                            artist.clone()
                        };
                        let ar_shown = fit(&ar_text, title_w);
                        let ar_w = width(&ar_shown) as u16;
                        let ar_r = Rect::new(text_x, y, ar_w, 1);
                        let ar_style = if artist.is_empty() {
                            with_bg(fg(t.dim))
                        } else if rect_contains(ar_r, mouse.0, mouse.1) {
                            with_bg(fg(t.bright).add_modifier(Modifier::UNDERLINED))
                        } else {
                            with_bg(fg(t.warm).add_modifier(Modifier::UNDERLINED))
                        };
                        f.render_widget(Paragraph::new(Span::styled(ar_shown, ar_style)), ar_r);
                        if !artist.is_empty() {
                            app.hits.artist_links.push((ar_r, artist.clone()));
                        }
                    }
                } else {
                    // Compact / Right-Side Spotify Queue Panel layout:
                    // [▶/pad 1] [art 4] [1] [Title / Artist] [dur or ×]
                    let art_x = row_r.x + 1;
                    let text_x = art_x + 5;
                    let show_remove = (is_hovered || is_selected) && removable.is_some();
                    let show_queue_next = !show_remove && queue_next.is_some();
                    let show_dur = !show_remove && !show_queue_next && row_r.width >= 32;
                    let right_w: u16 = if show_remove || show_queue_next {
                        3
                    } else if show_dur {
                        6
                    } else {
                        0
                    };
                    let text_w = row_r.right().saturating_sub(text_x + right_w + 1) as usize;

                    // Subtle hover play trigger on far left cell (keeps 4x2 art untouched!)
                    if !dragging && (is_hovered || is_selected) {
                        if let Some(y) = y0 {
                            let play_r = Rect::new(row_r.x, y, 1, 1);
                            let icon = if is_now_playing && playing_now {
                                "❚"
                            } else {
                                "▶"
                            };
                            f.render_widget(
                                Paragraph::new(Span::styled(icon, with_bg(bold(title_color)))),
                                play_r,
                            );
                            app.hits.buttons.push((play_r, ButtonAction::PlayQueueRow(sel_idx)));
                        }
                    }

                    // 4x2 Album art thumbnail
                    if let (Some(path), Some(y), true) = (&cover_path, y0, line1_vis) {
                        app.art.queue(path.clone(), Rect::new(art_x, y, 4, 2));
                    } else {
                        if let Some(y) = y0 {
                            f.render_widget(
                                Paragraph::new(Span::styled(
                                    " ♪  ",
                                    Style::default().fg(t.faint).bg(t.panel),
                                )),
                                Rect::new(art_x, y, 4, 1),
                            );
                        }
                        if let Some(y) = y1 {
                            f.render_widget(
                                Paragraph::new(Span::styled("    ", Style::default().bg(t.panel))),
                                Rect::new(art_x, y, 4, 1),
                            );
                        }
                    }

                    // Line 0: [eq] Title + right duration / remove ×
                    if let Some(y) = y0 {
                        if is_now_playing && text_w > 6 {
                            let eq_prefix = format!("{eq_glyph} ");
                            let eq_w = width(&eq_prefix);
                            let t_shown = fit(&title, text_w.saturating_sub(eq_w));
                            let tr_r = Rect::new(text_x + eq_w as u16, y, width(&t_shown) as u16, 1);
                            let t_st = if rect_contains(tr_r, mouse.0, mouse.1) {
                                with_bg(bold(t.gold).add_modifier(Modifier::UNDERLINED))
                            } else {
                                with_bg(bold(t.accent).add_modifier(Modifier::UNDERLINED))
                            };
                            app.hits.track_album_links.push((
                                tr_r,
                                artist.clone(),
                                title.clone(),
                                album.clone(),
                            ));
                            f.render_widget(
                                Paragraph::new(Line::from(vec![
                                    Span::styled(eq_prefix, with_bg(bold(t.accent))),
                                    Span::styled(t_shown, t_st),
                                ])),
                                Rect::new(text_x, y, text_w as u16, 1),
                            );
                        } else {
                            let t_shown = fit(&title, text_w);
                            f.render_widget(
                                Paragraph::new(Span::styled(t_shown, with_bg(bold(title_color)))),
                                Rect::new(text_x, y, text_w as u16, 1),
                            );
                        }

                        if show_remove {
                            if let Some(rm_act) = removable {
                                let rm_r = Rect::new(row_r.right().saturating_sub(3), y, 3, 1);
                                let rm_hover = rect_contains(rm_r, mouse.0, mouse.1);
                                let rm_style = if rm_hover {
                                    with_bg(bold(t.red))
                                } else {
                                    with_bg(fg(t.dim))
                                };
                                f.render_widget(Paragraph::new(Span::styled(" × ", rm_style)), rm_r);
                                app.hits.buttons.push((rm_r, rm_act));
                            }
                        } else if let Some(q_target) = queue_next {
                            let q_r = Rect::new(row_r.right().saturating_sub(3), y, 3, 1);
                            let q_hover = rect_contains(q_r, mouse.0, mouse.1);
                            let q_style = if q_hover {
                                with_bg(bold(t.accent))
                            } else {
                                with_bg(fg(t.dim))
                            };
                            f.render_widget(Paragraph::new(Span::styled(" ≡ ", q_style)), q_r);
                            app.hits.queue_next_btns.push((q_r, q_target));
                        } else if show_dur {
                            f.render_widget(
                                Paragraph::new(Span::styled(
                                    format!("{:>5}", dur_str),
                                    with_bg(fg(t.dim)),
                                )),
                                Rect::new(row_r.right().saturating_sub(6), y, 5, 1),
                            );
                        }
                    }

                    // Line 1: Artist link + subtle liked heart on right
                    if let Some(y) = y1 {
                        let ar_text = if artist.is_empty() {
                            "Unknown artist".to_string()
                        } else {
                            artist.clone()
                        };
                        let ar_shown = fit(&ar_text, text_w);
                        let ar_w = width(&ar_shown) as u16;
                        let ar_r = Rect::new(text_x, y, ar_w, 1);
                        let ar_style = if artist.is_empty() {
                            with_bg(fg(t.dim))
                        } else if rect_contains(ar_r, mouse.0, mouse.1) {
                            with_bg(fg(t.bright).add_modifier(Modifier::UNDERLINED))
                        } else {
                            with_bg(fg(t.warm).add_modifier(Modifier::UNDERLINED))
                        };
                        f.render_widget(Paragraph::new(Span::styled(ar_shown, ar_style)), ar_r);
                        if !artist.is_empty() {
                            app.hits.artist_links.push((ar_r, artist.clone()));
                        }
                        if liked && row_r.width >= 28 {
                            f.render_widget(
                                Paragraph::new(Span::styled("♥ ", with_bg(fg(t.accent)))),
                                Rect::new(row_r.right().saturating_sub(3), y, 2, 1),
                            );
                        }
                    }
                }

                app.hits.queue_rows.push((row_r, sel_idx, target));
            }
        }
    }

    // Thin vertical scrollbar when content overflows
    if has_scrollbar && body.height >= 3 {
        let sb_x = body.right().saturating_sub(1);
        let h = body.height as usize;
        let thumb_h = ((h * h) / total_h.max(1)).clamp(1, h);
        let thumb_top = if max_scroll > 0 {
            (scroll * (h.saturating_sub(thumb_h))) / max_scroll
        } else {
            0
        };
        for dy in 0..h {
            let (ch, color) = if dy >= thumb_top && dy < thumb_top + thumb_h {
                ("┃", t.dim)
            } else {
                ("│", t.faint)
            };
            f.render_widget(
                Paragraph::new(Span::styled(ch, fg(color))),
                Rect::new(sb_x, body.y + dy as u16, 1, 1),
            );
        }
    }
}

fn bar_gauge(ratio: f64, width: usize) -> (String, String) {
    if width == 0 {
        return (String::new(), String::new());
    }
    let filled = (ratio.clamp(0.0, 1.0) * width as f64).round() as usize;
    let filled = filled.min(width);
    ("█".repeat(filled), "░".repeat(width - filled))
}

fn spark_char(ratio: f64) -> char {
    const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    if ratio <= 0.01 {
        return '·';
    }
    let idx = ((ratio.clamp(0.0, 1.0) * 7.0).round() as usize).min(7);
    BLOCKS[idx]
}

fn stats_view(f: &mut Frame, app: &mut App, area: Rect) {
    app.refresh_stats_summary(false);
    let Some(sum) = app.stats_summary.clone() else {
        return;
    };
    let t = app.theme;
    let live_playing = app.pb.active && !app.pb.paused;

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(5),
            Constraint::Min(8),
        ])
        .split(area);

    // Row 0: Tabs + Range selector + Sort toggle
    {
        let bar = rows[0];
        let wide = bar.width >= 96;
        let tabs: [(&str, StatsTab, Option<usize>); 5] = [
            ("Overview", StatsTab::Overview, None),
            ("Artists", StatsTab::Artists, Some(sum.top_artists.len())),
            ("Tracks", StatsTab::Tracks, Some(sum.top_tracks.len())),
            ("Albums", StatsTab::Albums, Some(sum.top_albums.len())),
            ("History", StatsTab::History, Some(sum.recent_events.len())),
        ];
        let mut left_defs: Vec<(String, Style, Option<ButtonAction>)> = tabs
            .iter()
            .map(|&(name, tab, count)| {
                let label = match (wide, count) {
                    (true, Some(n)) => format!(" {name} {n} "),
                    _ => format!(" {name} "),
                };
                (
                    label,
                    pill(&t, app.stats_tab == tab, t.accent),
                    Some(ButtonAction::StatsTab(tab)),
                )
            })
            .collect();

        let mut right_defs: Vec<(String, Style, Option<ButtonAction>)> = Vec::new();
        if matches!(app.stats_tab, StatsTab::Artists | StatsTab::Tracks | StatsTab::Albums) {
            right_defs.push((
                format!(" o: {} ", app.stats_sort.label()),
                pill(&t, app.stats_sort == stats::StatsSort::Plays, t.warm),
                Some(ButtonAction::ToggleStatsSort),
            ));
        }
        if bar.width >= 92 {
            for r in stats::StatsRange::ALL {
                let short = match r {
                    stats::StatsRange::AllTime => "All Time",
                    stats::StatsRange::Days30 => "30d",
                    stats::StatsRange::Days7 => "7d",
                    stats::StatsRange::Today => "Today",
                };
                right_defs.push((
                    format!(" {short} "),
                    pill(&t, app.stats_range == r, t.gold),
                    Some(ButtonAction::StatsRange(r)),
                ));
            }
        } else {
            right_defs.push((
                format!(" w: {} ", app.stats_range.label()),
                pill(&t, true, t.gold),
                Some(ButtonAction::CycleStatsRange),
            ));
        }

        let right_w: u16 = right_defs
            .iter()
            .map(|(l, _, _)| width(l) as u16 + 1)
            .sum::<u16>();
        let left_area = Rect::new(bar.x, bar.y, bar.width.saturating_sub(right_w + 1), 1);
        let right_area = Rect::new(
            bar.right().saturating_sub(right_w),
            bar.y,
            right_w.min(bar.width),
            1,
        );
        button_row(f, &mut app.hits.buttons, left_area, std::mem::take(&mut left_defs));
        button_row(f, &mut app.hits.buttons, right_area, right_defs);
    }

    // Row 1: 4 KPI Summary Cards
    {
        let cards = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(26),
                Constraint::Percentage(24),
                Constraint::Percentage(25),
                Constraint::Percentage(25),
            ])
            .split(rows[1]);

        let time_title = if live_playing {
            "Listened · LIVE"
        } else {
            "Time Listened"
        };
        let time_main = stats::fmt_listen_duration(sum.total_secs);
        let time_sub = if live_playing {
            if let Some(sess) = app.active_session.as_ref() {
                format!("{} · now +{}", stats::fmt_minutes(sum.total_secs), stats::fmt_span(sess.total_listened_secs))
            } else {
                stats::fmt_minutes(sum.total_secs)
            }
        } else {
            stats::fmt_minutes(sum.total_secs)
        };
        render_kpi_card(f, &t, cards[0], time_title, &time_main, &time_sub, t.accent);

        let plays_main = format!("{} plays", stats::fmt_commas(sum.total_plays));
        let plays_sub = if sum.today_secs >= 1.0 {
            format!(
                "Today: {} ({})",
                stats::fmt_listen_duration(sum.today_secs),
                sum.today_plays
            )
        } else {
            "Today: 0m".into()
        };
        render_kpi_card(f, &t, cards[1], "Listens", &plays_main, &plays_sub, t.gold);
        if cards[1].width >= 24 {
            let (scrob_lbl, scrob_on, scrob_act) = if app.scrobble.lastfm.is_active() {
                (" ● Last.fm ", true, ButtonAction::Settings)
            } else if app.scrobble.listenbrainz.is_active() {
                (" ● LB ", true, ButtonAction::Settings)
            } else if app.scrobble.any_connected() {
                (" Scrob: OFF ", false, ButtonAction::Settings)
            } else {
                (" + Last.fm ", false, ButtonAction::LastFmLoginPrompt)
            };
            let w = width(scrob_lbl) as u16;
            let bx = cards[1].right().saturating_sub(w + 1);
            if bx > cards[1].x + 10 {
                button(
                    f,
                    &mut app.hits.buttons,
                    bx,
                    cards[1].y,
                    scrob_lbl,
                    pill(&t, scrob_on, t.accent),
                    scrob_act,
                );
            }
        }

        let explored_main = format!("{} artists", stats::fmt_commas(sum.unique_artists as u64));
        let explored_sub = format!("{} tracks · {} albums", sum.unique_tracks, sum.unique_albums);
        render_kpi_card(f, &t, cards[2], "Explored", &explored_main, &explored_sub, t.warm);

        let (streak_main, streak_sub) = if sum.current_streak_days > 0 {
            let peak = sum
                .peak_hour
                .map(|(h, _)| format!(" · Peak {}", stats::fmt_hour_label(h)))
                .unwrap_or_default();
            (
                format!("{}d streak", sum.current_streak_days),
                format!("Best {}d{peak}", sum.longest_streak_days),
            )
        } else if let Some((h, secs)) = sum.peak_hour {
            (
                format!("Peak {}", stats::fmt_hour_label(h)),
                format!("{} at peak hour", stats::fmt_listen_duration(secs)),
            )
        } else {
            ("0d streak".into(), "Play a song to start".into())
        };
        render_kpi_card(f, &t, cards[3], "Streak & Peak", &streak_main, &streak_sub, t.bright);
    }

    // Row 2: Tab body
    let body = rows[2];
    app.hits.track_list = body;
    let focused = app.focus == Focus::Main;

    match app.stats_tab {
        StatsTab::Overview => stats_overview_body(f, app, &sum, body, focused),
        StatsTab::Artists => stats_artists_list(f, app, &sum, body, focused),
        StatsTab::Tracks => stats_tracks_list(f, app, &sum, body, focused),
        StatsTab::Albums => stats_albums_list(f, app, &sum, body, focused),
        StatsTab::History => stats_history_list(f, app, &sum, body, focused),
    }
}

fn render_kpi_card(
    f: &mut Frame,
    t: &Theme,
    area: Rect,
    title: &str,
    value: &str,
    sub: &str,
    accent: Color,
) {
    let block = panel_colored(t, title, false, t.faint);
    let inner_r = inner(area);
    f.render_widget(block, area);
    if inner_r.width < 4 || inner_r.height < 2 {
        return;
    }
    let w = inner_r.width.saturating_sub(2) as usize;
    let lines = vec![
        Line::from(vec![
            Span::raw(" "),
            Span::styled(fit(value, w), bold(accent)),
        ]),
        Line::from(vec![
            Span::raw(" "),
            Span::styled(fit(sub, w), fg(t.dim)),
        ]),
    ];
    f.render_widget(Paragraph::new(lines), inner_r);
}

fn stats_overview_body(
    f: &mut Frame,
    app: &mut App,
    sum: &stats::StatsSummary,
    area: Rect,
    focused: bool,
) {
    let t = app.theme;
    let show_bottom = area.height >= 16;
    let vsplit = if show_bottom {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(9), Constraint::Length(8)])
            .split(area)
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(6)])
            .split(area)
    };

    // Top half: Top Artists + Top Tracks
    let top_cols = if vsplit[0].width >= 76 {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(52), Constraint::Percentage(48)])
            .split(vsplit[0])
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(vsplit[0])
    };

    // Top Artists panel
    {
        let block = panel_fx(
            app,
            format!("Top Artists · {} (2 for all)", app.stats_range.label()),
            focused,
        );
        if sum.top_artists.is_empty() {
            empty_state(
                f,
                &t,
                top_cols[0],
                block,
                "No artist listens in this range",
                "Play music or press w to switch to All Time",
            );
        } else {
            let r = inner(top_cols[0]);
            f.render_widget(block, top_cols[0]);
            let max_rows = r.height as usize;
            let max_val = sum
                .top_artists
                .first()
                .map(|a| a.listened_secs)
                .unwrap_or(1.0)
                .max(1.0);
            let w = r.width as usize;
            let bar_w = if w >= 52 { 14 } else if w >= 40 { 8 } else { 0 };
            let visible: Vec<_> = sum.top_artists.iter().take(max_rows).collect();
            let right_strs: Vec<String> = visible
                .iter()
                .map(|ar| {
                    format!(
                        "{} · {}× ({:.0}%)",
                        stats::fmt_minutes(ar.listened_secs),
                        ar.plays,
                        ar.share_pct
                    )
                })
                .collect();
            let max_right_w = right_strs.iter().map(|s| width(s)).max().unwrap_or(0);
            let name_w = w
                .saturating_sub(4 + max_right_w + if bar_w > 0 { bar_w + 3 } else { 2 })
                .max(6);
            for (i, (ar, right)) in visible.into_iter().zip(right_strs).enumerate() {
                let y = r.y + i as u16;
                let name_shown = fit(&ar.name, name_w);
                let name_actual_w = width(&name_shown);
                let name_x = r.x + 4;
                let link_rect = Rect::new(name_x, y, name_actual_w as u16, 1);
                let hovered = rect_contains(link_rect, app.mouse_pos.0, app.mouse_pos.1);
                app.hits.artist_links.push((link_rect, ar.name.clone()));

                let name_style = if hovered {
                    bold(t.bright).add_modifier(Modifier::UNDERLINED)
                } else if i == 0 {
                    bold(t.gold).add_modifier(Modifier::UNDERLINED)
                } else {
                    fg(t.warm).add_modifier(Modifier::UNDERLINED)
                };
                let mut spans = vec![
                    Span::styled(format!(" {:>2} ", i + 1), fg(if i < 3 { t.accent } else { t.dim })),
                    Span::styled(name_shown, name_style),
                    Span::raw(" ".repeat(name_w.saturating_sub(name_actual_w) + 1)),
                ];
                if bar_w > 0 {
                    let (fill, empty) = bar_gauge(ar.listened_secs / max_val, bar_w);
                    let bar_color = if i == 0 {
                        t.gold
                    } else if i < 3 {
                        t.accent
                    } else {
                        mix(t.accent, t.dim, 0.45)
                    };
                    spans.push(Span::styled(fill, fg(bar_color)));
                    spans.push(Span::styled(empty, fg(t.faint)));
                    spans.push(Span::raw("  "));
                }
                let rpad = max_right_w.saturating_sub(width(&right));
                if rpad > 0 {
                    spans.push(Span::raw(" ".repeat(rpad)));
                }
                spans.push(Span::styled(right, fg(t.dim)));
                f.render_widget(Paragraph::new(Line::from(spans)), Rect::new(r.x, y, r.width, 1));
            }
        }
    }

    // Top Tracks panel
    {
        let block = panel_fx(
            app,
            format!("Top Tracks · {} (3 for all)", app.stats_range.label()),
            false,
        );
        if sum.top_tracks.is_empty() {
            empty_state(
                f,
                &t,
                top_cols[1],
                block,
                "No track listens in this range",
                "Play songs to track minutes & play counts",
            );
        } else {
            let r = inner(top_cols[1]);
            f.render_widget(block, top_cols[1]);
            let max_rows = r.height as usize;
            let w = r.width as usize;
            for (i, tr) in sum.top_tracks.iter().take(max_rows).enumerate() {
                let y = r.y + i as u16;
                let right = format!("{} · {}×", stats::fmt_minutes(tr.listened_secs), tr.plays);
                let avail = w.saturating_sub(4 + width(&right) + 2);
                let title_budget = if tr.artist.is_empty() {
                    avail
                } else {
                    (avail * 3 / 5).max(8)
                };
                let title_shown = fit(&tr.title, title_budget);
                let mut used = width(&title_shown);
                let title_r = Rect::new(r.x + 4, y, used as u16, 1);
                let title_style = if rect_contains(title_r, app.mouse_pos.0, app.mouse_pos.1) {
                    bold(t.accent).add_modifier(Modifier::UNDERLINED)
                } else {
                    bold(if i == 0 { t.bright } else { t.text }).add_modifier(Modifier::UNDERLINED)
                };
                app.hits.track_album_links.push((
                    title_r,
                    tr.artist.clone(),
                    tr.title.clone(),
                    tr.album.clone(),
                ));
                let mut spans = vec![
                    Span::styled(format!(" {:>2} ", i + 1), fg(if i < 3 { t.accent } else { t.dim })),
                    Span::styled(title_shown, title_style),
                ];
                if !tr.artist.is_empty() && used + 4 < avail {
                    spans.push(Span::styled(" · ", fg(t.faint)));
                    used += 3;
                    let ar_shown = fit(&tr.artist, avail.saturating_sub(used));
                    let ar_w = width(&ar_shown);
                    let ar_x = r.x + 4 + used as u16;
                    let link_rect = Rect::new(ar_x, y, ar_w as u16, 1);
                    let ar_style = if rect_contains(link_rect, app.mouse_pos.0, app.mouse_pos.1) {
                        fg(t.bright).add_modifier(Modifier::UNDERLINED)
                    } else {
                        fg(t.warm).add_modifier(Modifier::UNDERLINED)
                    };
                    app.hits.artist_links.push((link_rect, tr.artist.clone()));
                    spans.push(Span::styled(ar_shown, ar_style));
                    used += ar_w;
                }
                spans.push(Span::raw(" ".repeat(avail.saturating_sub(used) + 1)));
                spans.push(Span::styled(right, fg(t.dim)));
                f.render_widget(Paragraph::new(Line::from(spans)), Rect::new(r.x, y, r.width, 1));
            }
        }
    }

    if !show_bottom {
        return;
    }

    // Bottom half: 14-Day Activity Chart + 24h Listening Clock & Recent
    let bot_cols = if vsplit[1].width >= 76 {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(52), Constraint::Percentage(48)])
            .split(vsplit[1])
    } else {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(100)])
            .split(vsplit[1])
    };

    // 14-Day Activity bar chart
    {
        let total_14d: f64 = sum.recent_days.iter().map(|d| d.2).sum();
        let max_day = sum
            .recent_days
            .iter()
            .map(|d| d.2)
            .fold(0.0f64, f64::max);
        let title = format!(
            "Last 14 Days · {} (peak {})",
            stats::fmt_listen_duration(total_14d),
            stats::fmt_listen_duration(max_day)
        );
        let block = panel_colored(&t, title, false, t.faint);
        let r = inner(bot_cols[0]);
        f.render_widget(block, bot_cols[0]);
        if r.height >= 4 && r.width >= 30 {
            let max_v = max_day.max(60.0);
            let bar_rows = (r.height.saturating_sub(2)).min(4) as usize;
            let mut lines: Vec<Line> = Vec::new();
            for row_idx in (0..bar_rows).rev() {
                let mut spans = vec![Span::raw(" ")];
                for (di, (_, _, secs, _)) in sum.recent_days.iter().enumerate() {
                    let level = (*secs / max_v).clamp(0.0, 1.0) * bar_rows as f64;
                    let cell_fill = (level - row_idx as f64).clamp(0.0, 1.0);
                    let glyph = if cell_fill >= 0.85 {
                        "██"
                    } else if cell_fill >= 0.55 {
                        "▆▆"
                    } else if cell_fill >= 0.25 {
                        "▄▄"
                    } else if cell_fill > 0.02 || (row_idx == 0 && *secs >= 1.0) {
                        "▁▁"
                    } else if row_idx == 0 {
                        "··"
                    } else {
                        "  "
                    };
                    let color = if di + 1 == sum.recent_days.len() {
                        t.gold
                    } else if cell_fill > 0.02 {
                        t.accent
                    } else {
                        t.faint
                    };
                    spans.push(Span::styled(glyph, fg(color)));
                    spans.push(Span::raw(" "));
                }
                lines.push(Line::from(spans));
            }
            let mut label_spans = vec![Span::raw(" ")];
            for (di, (_, short, _, _)) in sum.recent_days.iter().enumerate() {
                let st = if di + 1 == sum.recent_days.len() {
                    bold(t.gold)
                } else {
                    fg(t.dim)
                };
                label_spans.push(Span::styled(format!("{short:<2} "), st));
            }
            lines.push(Line::from(label_spans));
            f.render_widget(Paragraph::new(lines), r);
        }
    }

    if bot_cols.len() >= 2 {
        let block = panel_colored(&t, "Listening Clock (24h) & Recent (5 for log)", false, t.faint);
        let r = inner(bot_cols[1]);
        f.render_widget(block, bot_cols[1]);
        if r.height >= 4 && r.width >= 24 {
            let max_h = sum.hourly_secs.iter().copied().fold(0.0f64, f64::max).max(1.0);
            let mut clock_spans = vec![Span::styled(" 0h ", fg(t.dim))];
            for (h, &secs) in sum.hourly_secs.iter().enumerate() {
                let ratio = secs / max_h;
                let ch = spark_char(ratio);
                let col = if sum.peak_hour.map(|(ph, _)| ph) == Some(h) && secs >= 1.0 {
                    t.gold
                } else if secs >= 1.0 {
                    t.accent
                } else {
                    t.faint
                };
                clock_spans.push(Span::styled(ch.to_string(), fg(col)));
            }
            clock_spans.push(Span::styled(" 23h", fg(t.dim)));

            let mut lines = vec![Line::from(clock_spans)];
            lines.push(Line::from(Span::styled(
                "    12a   6a    12p   6p",
                fg(t.faint),
            )));
            let now = now_ts();
            let w = r.width.saturating_sub(2) as usize;
            if sum.recent_events.is_empty() {
                lines.push(Line::from(Span::styled(
                    " Play a song to populate live recent history",
                    fg(t.dim),
                )));
            } else {
                for (row_i, ev) in sum
                    .recent_events
                    .iter()
                    .take((r.height as usize).saturating_sub(2))
                    .enumerate()
                {
                    let row_y = r.y + 2 + row_i as u16;
                    let ago = stats::fmt_relative_ts(ev.started_at, now);
                    let span = stats::fmt_span(ev.listened_secs);
                    let right = format!("{span} · {ago}");
                    let left_w = w.saturating_sub(width(&right) + 4);
                    let title_budget = if ev.artist.is_empty() {
                        left_w
                    } else {
                        (left_w * 3 / 5).max(8)
                    };
                    let t_shown = fit(&ev.title, title_budget);
                    let t_w = width(&t_shown);
                    let mut used = t_w;
                    let t_r = Rect::new(r.x + 3, row_y, t_w as u16, 1);
                    let t_st = if rect_contains(t_r, app.mouse_pos.0, app.mouse_pos.1) {
                        fg(t.accent).add_modifier(Modifier::UNDERLINED)
                    } else {
                        fg(t.text).add_modifier(Modifier::UNDERLINED)
                    };
                    app.hits.track_album_links.push((
                        t_r,
                        ev.artist.clone(),
                        ev.title.clone(),
                        ev.album.clone(),
                    ));
                    let mut row_spans = vec![
                        Span::styled(
                            if ev.counted_play { " ● " } else { " · " },
                            fg(if ev.counted_play { t.accent } else { t.dim }),
                        ),
                        Span::styled(t_shown, t_st),
                    ];
                    if !ev.artist.is_empty() && used + 4 < left_w {
                        row_spans.push(Span::styled(" — ", fg(t.faint)));
                        used += 3;
                        let ar_shown = fit(&ev.artist, left_w.saturating_sub(used));
                        let ar_w = width(&ar_shown);
                        let ar_r = Rect::new(r.x + 3 + used as u16, row_y, ar_w as u16, 1);
                        let ar_st = if rect_contains(ar_r, app.mouse_pos.0, app.mouse_pos.1) {
                            fg(t.bright).add_modifier(Modifier::UNDERLINED)
                        } else {
                            fg(t.warm).add_modifier(Modifier::UNDERLINED)
                        };
                        app.hits.artist_links.push((ar_r, ev.artist.clone()));
                        row_spans.push(Span::styled(ar_shown, ar_st));
                        used += ar_w;
                    }
                    let pad = left_w.saturating_sub(used) + 1;
                    row_spans.push(Span::raw(" ".repeat(pad)));
                    row_spans.push(Span::styled(right, fg(t.dim)));
                    lines.push(Line::from(row_spans));
                }
            }
            f.render_widget(Paragraph::new(lines), r);
        }
    }
}

fn stats_artists_list(
    f: &mut Frame,
    app: &mut App,
    sum: &stats::StatsSummary,
    area: Rect,
    focused: bool,
) {
    let t = app.theme;
    let block = panel_fx(
        app,
        format!(
            "Top Artists · {} · {} artists (Enter/click to open artist)",
            app.stats_range.label(),
            sum.top_artists.len()
        ),
        focused,
    );
    if sum.top_artists.is_empty() {
        empty_state(
            f,
            &t,
            area,
            block,
            "No artist listens yet",
            "Play tracks or press w to change time range",
        );
        return;
    }

    let max_val = sum
        .top_artists
        .first()
        .map(|a| match app.stats_sort {
            stats::StatsSort::Minutes => a.listened_secs,
            stats::StatsSort::Plays => a.plays as f64,
        })
        .unwrap_or(1.0)
        .max(1.0);
    let offset = app.stats_list_state.offset();
    let total_w = (area.width as usize).saturating_sub(5);
    let items: Vec<ListItem> = sum
        .top_artists
        .iter()
        .enumerate()
        .map(|(i, ar)| {
            let val = match app.stats_sort {
                stats::StatsSort::Minutes => ar.listened_secs,
                stats::StatsSort::Plays => ar.plays as f64,
            };
            let time_label = if ar.listened_secs >= 3600.0 {
                format!(
                    "{} ({})",
                    stats::fmt_listen_duration(ar.listened_secs),
                    stats::fmt_minutes(ar.listened_secs)
                )
            } else {
                stats::fmt_minutes(ar.listened_secs)
            };
            let right1 = format!("{} · {} plays", time_label, stats::fmt_commas(ar.plays));
            let lead = format!("{:>3}  ", i + 1);
            let name_w = total_w.saturating_sub(width(&lead) + width(&right1) + 2).max(8);
            let name = fit(&ar.name, name_w);
            let pad1 = name_w.saturating_sub(width(&name)) + 2;

            let bar_w = total_w.saturating_sub(32).clamp(10, 34);
            let (fill, empty) = bar_gauge(val / max_val, bar_w);
            let bar_col = if i == 0 {
                t.gold
            } else if i < 3 {
                t.accent
            } else {
                mix(t.accent, t.dim, 0.35)
            };
            let meta2 = format!(
                "  {:.1}% of time · {} track{}",
                ar.share_pct,
                ar.unique_tracks,
                if ar.unique_tracks == 1 { "" } else { "s" }
            );
            let name_actual = width(&name);
            let mut name_style = bold(if i == 0 { t.gold } else { t.bright }).add_modifier(Modifier::UNDERLINED);
            if let Some(y2) = second_line(area, offset, i) {
                let r = Rect::new(
                    area.x + 3 + width(&lead) as u16,
                    y2.saturating_sub(1),
                    name_actual as u16,
                    1,
                );
                if rect_contains(r, app.mouse_pos.0, app.mouse_pos.1) {
                    name_style = bold(t.accent).add_modifier(Modifier::UNDERLINED);
                }
                app.hits.artist_links.push((r, ar.name.clone()));
            }
            let l1 = Line::from(vec![
                Span::styled(lead, bold(if i < 3 { t.accent } else { t.dim })),
                Span::styled(name, name_style),
                Span::raw(" ".repeat(pad1)),
                Span::styled(right1, fg(t.text)),
            ]);
            let l2 = Line::from(vec![
                Span::raw("     "),
                Span::styled(fill, fg(bar_col)),
                Span::styled(empty, fg(t.faint)),
                Span::styled(fit(&meta2, total_w.saturating_sub(5 + bar_w)), fg(t.dim)),
            ]);
            ListItem::new(vec![l1, l2])
        })
        .collect();
    f.render_stateful_widget(list(&t, items, block), area, &mut app.stats_list_state);
}

fn stats_tracks_list(
    f: &mut Frame,
    app: &mut App,
    sum: &stats::StatsSummary,
    area: Rect,
    focused: bool,
) {
    let t = app.theme;
    let block = panel_fx(
        app,
        format!(
            "Top Tracks · {} · {} tracks (Enter/double-click to play)",
            app.stats_range.label(),
            sum.top_tracks.len()
        ),
        focused,
    );
    if sum.top_tracks.is_empty() {
        empty_state(
            f,
            &t,
            area,
            block,
            "No track listens yet",
            "Play tracks or press w to change time range",
        );
        return;
    }

    let offset = app.stats_list_state.offset();
    let items: Vec<ListItem> = sum
        .top_tracks
        .iter()
        .enumerate()
        .map(|(i, tr)| {
            let cached_file = tr
                .filename
                .as_deref()
                .filter(|fname| app.lib.entries.contains_key(*fname))
                .map(str::to_string)
                .or_else(|| cache::find_cached_track(&app.lib, &tr.title, &tr.artist, tr.duration_sec, None));
            let playing = cached_file
                .as_deref()
                .is_some_and(|f| app.player.current_file.as_deref() == Some(f));

            let mut row = Row::new(&t, tr.title.clone());
            if second_line(area, offset, i).is_some() {
                row.thumb = cached_file.as_deref().and_then(|f| app.cover_path_for(f));
            }
            row.lead = if playing {
                let icon = if app.pb.paused { "||" } else { ">" };
                (format!(" {icon}"), bold(t.accent))
            } else {
                (format!("{:>2}", i + 1), fg(if i < 3 { t.accent } else { t.dim }))
            };
            if playing {
                row.title_color = t.accent;
            }
            row.artist = tr.artist.clone();
            row.album = tr.album.clone();
            row.right = (
                format!("{} · {}×", stats::fmt_minutes(tr.listened_secs), tr.plays),
                fg(if i < 3 { t.gold } else { t.text }),
            );
            row.badge = if cached_file.is_some() {
                ("* cached".into(), fg(t.accent))
            } else {
                ("archived".into(), fg(t.dim))
            };
            row.queue_next = Some(match cached_file {
                Some(f) => QueueNextTarget::File(f),
                None => QueueNextTarget::Job(Box::new(Job {
                    source: "audiosearch:".into(),
                    title: tr.title.clone(),
                    artist: tr.artist.clone(),
                    album: tr.album.clone(),
                    duration_sec: tr.duration_sec,
                    ..Job::default()
                })),
            });
            row.build(
                &t,
                area,
                second_line(area, offset, i),
                app.mouse_pos,
                &mut app.hits,
                &mut app.art,
            )
        })
        .collect();
    f.render_stateful_widget(list(&t, items, block), area, &mut app.stats_list_state);
}

fn stats_albums_list(
    f: &mut Frame,
    app: &mut App,
    sum: &stats::StatsSummary,
    area: Rect,
    focused: bool,
) {
    let t = app.theme;
    let block = panel_fx(
        app,
        format!(
            "Top Albums · {} · {} albums (Enter/double-click to open)",
            app.stats_range.label(),
            sum.top_albums.len()
        ),
        focused,
    );
    if sum.top_albums.is_empty() {
        empty_state(
            f,
            &t,
            area,
            block,
            "No album listens yet",
            "Play tracks with album metadata or press w to change range",
        );
        return;
    }

    let max_val = sum
        .top_albums
        .first()
        .map(|a| match app.stats_sort {
            stats::StatsSort::Minutes => a.listened_secs,
            stats::StatsSort::Plays => a.plays as f64,
        })
        .unwrap_or(1.0)
        .max(1.0);
    let offset = app.stats_list_state.offset();
    let total_w = (area.width as usize).saturating_sub(5);
    let items: Vec<ListItem> = sum
        .top_albums
        .iter()
        .enumerate()
        .map(|(i, al)| {
            let val = match app.stats_sort {
                stats::StatsSort::Minutes => al.listened_secs,
                stats::StatsSort::Plays => al.plays as f64,
            };
            let right1 = format!(
                "{} · {} plays",
                stats::fmt_minutes(al.listened_secs),
                stats::fmt_commas(al.plays)
            );
            let lead = format!("{:>3}  ", i + 1);
            let title_w = total_w.saturating_sub(width(&lead) + width(&right1) + 2).max(8);
            let title = fit(&al.album, title_w);
            let pad1 = title_w.saturating_sub(width(&title)) + 2;

            let ar_w = 24usize.min(total_w / 2);
            let ar_shown = fit(&al.artist, ar_w);
            let ar_actual = width(&ar_shown);
            let title_actual = width(&title);
            let mut title_style = bold(if i == 0 { t.gold } else { t.bright }).add_modifier(Modifier::UNDERLINED);
            let mut ar_style = fg(t.warm).add_modifier(Modifier::UNDERLINED);
            if let Some(y) = second_line(area, offset, i) {
                let tr = Rect::new(
                    area.x + 3 + width(&lead) as u16,
                    y.saturating_sub(1),
                    title_actual as u16,
                    1,
                );
                if rect_contains(tr, app.mouse_pos.0, app.mouse_pos.1) {
                    title_style = bold(t.accent).add_modifier(Modifier::UNDERLINED);
                }
                app.hits
                    .album_links
                    .push((tr, al.artist.clone(), al.album.clone()));
                if !ar_shown.is_empty() {
                    let r = Rect::new(area.x + 8, y, ar_actual as u16, 1);
                    if rect_contains(r, app.mouse_pos.0, app.mouse_pos.1) {
                        ar_style = fg(t.bright).add_modifier(Modifier::UNDERLINED);
                    }
                    app.hits.artist_links.push((r, al.artist.clone()));
                }
            }
            let bar_w = total_w.saturating_sub(8 + ar_w + 2).clamp(8, 30);
            let (fill, empty) = bar_gauge(val / max_val, bar_w);

            let l1 = Line::from(vec![
                Span::styled(lead, bold(if i < 3 { t.accent } else { t.dim })),
                Span::styled(title, title_style),
                Span::raw(" ".repeat(pad1)),
                Span::styled(right1, fg(t.text)),
            ]);
            let l2 = Line::from(vec![
                Span::raw("     "),
                Span::styled(ar_shown, ar_style),
                Span::raw(" ".repeat(ar_w.saturating_sub(ar_actual) + 2)),
                Span::styled(fill, fg(if i < 3 { t.accent } else { mix(t.accent, t.dim, 0.4) })),
                Span::styled(empty, fg(t.faint)),
            ]);
            ListItem::new(vec![l1, l2])
        })
        .collect();
    f.render_stateful_widget(list(&t, items, block), area, &mut app.stats_list_state);
}

fn stats_history_list(
    f: &mut Frame,
    app: &mut App,
    sum: &stats::StatsSummary,
    area: Rect,
    focused: bool,
) {
    let t = app.theme;
    let block = panel_fx(
        app,
        format!(
            "Listening History · {} · {} events (Enter/double-click to replay)",
            app.stats_range.label(),
            sum.recent_events.len()
        ),
        focused,
    );
    if sum.recent_events.is_empty() {
        empty_state(
            f,
            &t,
            area,
            block,
            "No live history events yet",
            "Play any song for at least 3 seconds to start logging history",
        );
        return;
    }

    let now = now_ts();
    let offset = app.stats_list_state.offset();
    let items: Vec<ListItem> = sum
        .recent_events
        .iter()
        .enumerate()
        .map(|(i, ev)| {
            let cached_file = ev
                .filename
                .as_deref()
                .filter(|fname| app.lib.entries.contains_key(*fname))
                .map(str::to_string)
                .or_else(|| cache::find_cached_track(&app.lib, &ev.title, &ev.artist, ev.duration_sec, None));
            let mut row = Row::new(&t, ev.title.clone());
            if second_line(area, offset, i).is_some() {
                row.thumb = cached_file.as_deref().and_then(|f| app.cover_path_for(f));
            }
            row.lead = if ev.counted_play {
                (" ●".into(), bold(t.accent))
            } else {
                (" ·".into(), fg(t.dim))
            };
            row.artist = ev.artist.clone();
            row.album = ev.album.clone();
            row.right = (stats::fmt_relative_ts(ev.started_at, now), fg(t.dim));
            row.badge = if ev.counted_play {
                (stats::fmt_span(ev.listened_secs), fg(t.gold))
            } else {
                (format!("{} partial", stats::fmt_span(ev.listened_secs)), fg(t.dim))
            };
            row.queue_next = Some(match cached_file {
                Some(f) => QueueNextTarget::File(f),
                None => QueueNextTarget::Job(Box::new(Job {
                    source: "audiosearch:".into(),
                    title: ev.title.clone(),
                    artist: ev.artist.clone(),
                    album: ev.album.clone(),
                    duration_sec: ev.duration_sec,
                    ..Job::default()
                })),
            });
            row.build(
                &t,
                area,
                second_line(area, offset, i),
                app.mouse_pos,
                &mut app.hits,
                &mut app.art,
            )
        })
        .collect();
    f.render_stateful_widget(list(&t, items, block), area, &mut app.stats_list_state);
}

fn search_view(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(6)])
        .split(area);

    let count = |kind: &[&str]| {
        app.search_albums_list
            .iter()
            .filter(|a| kind.contains(&a.record_type.as_str()))
            .count()
    };
    let tabs = [
        ("Songs", SearchTab::Songs, app.search_results.len()),
        ("All", SearchTab::AllReleases, app.search_albums_list.len()),
        ("Albums", SearchTab::Albums, count(&["album", "compile"])),
        ("EPs", SearchTab::Eps, count(&["ep"])),
        ("Singles", SearchTab::Singles, count(&["single"])),
    ];
    let wide = rows[0].width >= 62;
    let defs = tabs
        .iter()
        .map(|&(name, tab, n)| {
            let label = if wide { format!(" {name} {n} ") } else { format!(" {name} ") };
            (
                label,
                pill(&t, app.search_tab == tab, t.accent),
                Some(ButtonAction::SearchTab(tab)),
            )
        })
        .collect();
    button_row(f, &mut app.hits.buttons, rows[0], defs);

    let area = rows[1];
    app.hits.track_list = area;
    let block = panel(&t, "Results", true);
    let waiting = app.busy;
    let query = app.last_search_query.clone();
    let empty = |f: &mut Frame, block: Block| {
        if waiting {
            empty_state(f, &t, area, block, "Searching…", &query);
        } else if query.is_empty() {
            empty_state(f, &t, area, block, "Find something to play", "Type a song, artist or album above");
        } else {
            empty_state(f, &t, area, block, "No results", "Try another search or tab");
        }
    };

    if app.search_tab == SearchTab::Songs {
        if app.search_results.is_empty() {
            return empty(f, block);
        }
        let range = window(&mut app.search_state, app.search_results.len(), area);
        let offset = range.start;
        let results = app.search_results[range.clone()].to_vec();
        let items: Vec<ListItem> = results
            .iter()
            .enumerate()
            .map(|(k, r)| {
                let i = offset + k;
                let (title, artist) = r.song_name();
                let saved = app.saved_ids.contains(&r.id) || app.is_saved(&title, &artist, r.seconds());
                let row_artist = if artist.is_empty() { r.uploader.clone() } else { artist };
                let stream_info = app
                    .song_streams_for(&title, &row_artist, Some(&r.id))
                    .or_else(|| {
                        (r.plays > 0).then_some(streams::SongStreams {
                            plays: r.plays,
                            daily: None,
                            source: streams::StreamSource::YouTubeMusic,
                            fetched_at: 0,
                        })
                    });
                let mut row = Row::new(&t, title);
                row.thumb = app.thumbs.get(&format!("yt:{}", r.id)).cloned();
                row.artist = row_artist;
                row.album = r.album.clone();
                if let Some(src) = r.source_label() {
                    row.meta = src.into();
                }
                if let Some(st) = stream_info {
                    let exact = area.width >= 84;
                    let lbl = streams::fmt_row_plays(&st, exact);
                    if !lbl.is_empty() {
                        let style = match st.source {
                            streams::StreamSource::Spotify => fg(t.dim),
                            streams::StreamSource::YouTubeMusic => fg(t.faint),
                        };
                        row.plays = (lbl, style);
                    }
                }
                row.right = (r.duration.clone(), fg(t.dim));
                if saved {
                    row.badge = ("* saved".into(), fg(t.accent));
                }
                row.queue_next = Some(QueueNextTarget::Job(Box::new(Job::from_upload(r))));
                row.build(&t, area, second_line(area, offset, i), app.mouse_pos, &mut app.hits, &mut app.art)
            })
            .collect();
        render_window(f, &t, items, block, area, &app.search_state, range);
    } else {
        let albums = app.filtered_search_albums();
        if albums.is_empty() {
            return empty(f, block);
        }
        let range = window(&mut app.search_album_state, albums.len(), area);
        let items = release_rows(app, area, &albums, range.clone());
        render_window(f, &t, items, block, area, &app.search_album_state, range);
    }
}

/// Square art on the left, title/details/buttons on the right.
fn hero(
    f: &mut Frame,
    app: &mut App,
    area: Rect,
    art: Option<PathBuf>,
    title: String,
    details: Vec<(String, Color)>,
    first_detail_artist_link: Option<String>,
    buttons: Vec<(String, Style, Option<ButtonAction>)>,
) {
    let t = app.theme;
    f.render_widget(panel(&t, "", false), area);
    let body = inner(area);
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(18), Constraint::Length(2), Constraint::Min(10)])
        .split(body);
    if let Some(path) = art {
        app.art.queue(path, cols[0]);
    }
    let w = cols[2].width as usize;
    let mut lines = vec![Line::from(Span::styled(fit(&title, w), bold(t.bright)))];
    for (idx, (s, c)) in details.into_iter().enumerate() {
        let shown = fit(&s, w);
        let mut st = fg(c);
        if idx == 0 {
            if let Some(ref artist_name) = first_detail_artist_link {
                if !artist_name.is_empty() && !shown.is_empty() {
                    let link_r = Rect::new(cols[2].x, cols[2].y + 1, width(&shown) as u16, 1);
                    st = if rect_contains(link_r, app.mouse_pos.0, app.mouse_pos.1) {
                        fg(t.bright).add_modifier(Modifier::UNDERLINED)
                    } else {
                        fg(c).add_modifier(Modifier::UNDERLINED)
                    };
                    app.hits.artist_links.push((link_r, artist_name.clone()));
                }
            }
        }
        lines.push(Line::from(Span::styled(shown, st)));
    }
    f.render_widget(Paragraph::new(lines), cols[2]);
    let by = Rect::new(cols[2].x, cols[2].bottom().saturating_sub(1), cols[2].width, 1);
    button_row(f, &mut app.hits.buttons, by, buttons);
}

fn artist_view(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    let Some(prof) = app.artist_profile.clone() else {
        let name = app.artist_loading_name.clone();
        let (head, hint) = match name {
            Some(n) => ("Loading artist…", n),
            None => ("No artist selected", "Click any artist name".to_string()),
        };
        empty_state(f, &t, area, panel(&t, "Artist", true), head, &hint);
        return;
    };
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(11), Constraint::Length(1), Constraint::Min(6)])
        .split(area);

    let liked = app.is_artist_liked(&prof.name);
    let saved = app
        .lib
        .entries
        .values()
        .filter(|e| crate::names::same_artist(&e.artist, &prof.name))
        .count();
    let mut details = vec![(format!("{saved} songs downloaded"), t.text)];
    let (ar_secs, ar_plays) = app.stats.artist_totals(&prof.name, app.active_session.as_ref());
    if ar_secs >= 1.0 || ar_plays > 0 {
        details.push((
            format!(
                "Your listens: {} ({}) · {} plays",
                stats::fmt_listen_duration(ar_secs),
                stats::fmt_minutes(ar_secs),
                stats::fmt_commas(ar_plays)
            ),
            t.accent,
        ));
    }
    let total_streams = app.meta_cache.artist_total_streams(&prof.name);
    match (total_streams, prof.fans) {
        (Some(s), Some(fans)) => {
            details.push((
                format!("{} · {}", streams::fmt_artist_total_streams(s), fmt_fans(fans)),
                t.dim,
            ));
        }
        (Some(s), None) => {
            details.push((streams::fmt_artist_total_streams(s), t.dim));
        }
        (None, Some(fans)) => {
            details.push((fmt_fans(fans), t.dim));
        }
        (None, None) => {}
    }
    details.push((prof.source.clone(), t.faint));
    let art = app.artist_avatar_path.clone();
    hero(
        f,
        app,
        rows[0],
        art,
        prof.name.clone(),
        details,
        None,
        vec![
            (
                if liked { " ♥ Following " } else { " ♥ Follow " }.into(),
                pill(&t, liked, t.gold),
                Some(ButtonAction::ToggleLikeArtist),
            ),
            (" ↓ Top tracks ".into(), pill(&t, false, t.accent), Some(ButtonAction::ArtistImportAll)),
            (" ← Back ".into(), pill(&t, false, t.accent), Some(ButtonAction::Home)),
        ],
    );

    let count = |kind: &[&str]| {
        prof.albums
            .iter()
            .filter(|a| kind.contains(&a.record_type.as_str()))
            .count()
    };
    let tabs = [
        ("Top", ArtistTab::TopTracks, prof.top_tracks.len()),
        ("All", ArtistTab::All, prof.albums.len()),
        ("Albums", ArtistTab::Albums, count(&["album", "compile"])),
        ("EPs", ArtistTab::Eps, count(&["ep"])),
        ("Singles", ArtistTab::Singles, count(&["single"])),
    ];
    let wide = rows[1].width >= 62;
    let defs = tabs
        .iter()
        .map(|&(name, tab, n)| {
            let label = if wide { format!(" {name} {n} ") } else { format!(" {name} ") };
            (
                label,
                pill(&t, app.artist_tab == tab, t.accent),
                Some(ButtonAction::ArtistTab(tab)),
            )
        })
        .collect();
    button_row(f, &mut app.hits.buttons, rows[1], defs);

    let area = rows[2];
    app.hits.track_list = area;
    let focused = app.focus == Focus::Main;
    if app.artist_tab == ArtistTab::TopTracks {
        let range = window(&mut app.artist_track_state, prof.top_tracks.len(), area);
        let items = spec_rows(app, area, &prof.top_tracks, range.clone(), None, true);
        let block = panel(&t, "Top tracks", focused);
        render_window(f, &t, items, block, area, &app.artist_track_state, range);
    } else {
        let albums = app.filtered_artist_albums();
        let block = panel(&t, "Discography", focused);
        if albums.is_empty() {
            empty_state(f, &t, area, block, "No releases", "Nothing in this category");
            return;
        }
        let range = window(&mut app.artist_album_state, albums.len(), area);
        let items = release_rows(app, area, &albums, range.clone());
        render_window(f, &t, items, block, area, &app.artist_album_state, range);
    }
}

fn album_view(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    let Some(det) = app.album_detail.clone() else {
        let name = app.album_loading_name.clone();
        let (head, hint) = match name {
            Some(n) => ("Loading album…", n),
            None => ("Album unavailable", "Press Esc to go back".to_string()),
        };
        empty_state(f, &t, area, panel(&t, "Album", true), head, &hint);
        app.hits
            .buttons
            .push((Rect::new(area.x + 2, area.y, 7, 1), ButtonAction::AlbumBack));
        return;
    };
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(11), Constraint::Min(6)])
        .split(area);

    let saved = det
        .tracks
        .iter()
        .filter(|tr| app.is_saved(&tr.title, &tr.artist, tr.duration_sec))
        .count();
    let album_streams: u64 = det
        .tracks
        .iter()
        .filter_map(|tr| app.song_streams_for(&tr.title, &tr.artist, None))
        .filter(|s| s.source == streams::StreamSource::Spotify)
        .map(|s| s.plays)
        .sum();
    let album_meta = if album_streams > 0 {
        format!(
            "{} · {} · {} tracks · {} Spotify streams",
            det.type_badge(),
            det.release_date,
            det.tracks.len(),
            streams::fmt_plays_compact(album_streams)
        )
    } else {
        format!("{} · {} · {} tracks", det.type_badge(), det.release_date, det.tracks.len())
    };
    let art = app.album_cover_path.clone();
    hero(
        f,
        app,
        rows[0],
        art,
        det.title.clone(),
        vec![
            (det.artist.clone(), t.warm),
            (album_meta, t.dim),
            (format!("{saved} / {} downloaded", det.tracks.len()), t.text),
        ],
        Some(det.artist.clone()),
        vec![
            (" ↓ Download all ".into(), pill(&t, false, t.accent), Some(ButtonAction::AlbumImportAll)),
            (" Artist ".into(), pill(&t, false, t.accent), Some(ButtonAction::OpenAlbumArtist)),
            (" ← Back ".into(), pill(&t, false, t.accent), Some(ButtonAction::AlbumBack)),
        ],
    );

    let area = rows[1];
    app.hits.track_list = area;
    let range = window(&mut app.album_track_state, det.tracks.len(), area);
    let items = spec_rows(app, area, &det.tracks, range.clone(), det.cover_url.as_deref(), false);
    let block = panel(&t, "Tracklist", app.focus == Focus::Main);
    render_window(f, &t, items, block, area, &app.album_track_state, range);
}

fn settings_view(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    let (left, keys) = if area.width >= 88 {
        let c = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Min(46), Constraint::Length(44)])
            .split(area);
        (c[0], Some(c[1]))
    } else {
        (area, None)
    };

    let tab_split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(10)])
        .split(left);

    // Top Settings category switcher: General vs Effects
    f.render_widget(panel_fx(app, "Settings", false), tab_split[0]);
    let fx_count = app.lib.effects.enabled_count();
    let fx_total = crate::effects::EffectId::ALL.len();
    button_row(
        f,
        &mut app.hits.buttons,
        inner(tab_split[0]),
        vec![
            (
                " 1 General & Spotify ".into(),
                pill(&t, app.settings_tab == SettingsTab::General, t.accent),
                Some(ButtonAction::SettingsTab(SettingsTab::General)),
            ),
            (
                format!(" 2 Effects ({fx_count}/{fx_total}) "),
                pill(&t, app.settings_tab == SettingsTab::Effects, t.gold),
                Some(ButtonAction::SettingsTab(SettingsTab::Effects)),
            ),
        ],
    );

    let content = tab_split[1];
    if app.settings_tab == SettingsTab::Effects {
        settings_effects_tab(f, app, content);
    } else {
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(7),
                Constraint::Length(7),
                Constraint::Length(4),
                Constraint::Length(3),
                Constraint::Min(5),
            ])
            .split(content);

        // Storage
        f.render_widget(panel_fx(app, "Storage", false), rows[0]);
        let body = inner(rows[0]);
        let used = total_cache_bytes(&app.lib);
        let ratio = (used as f64 / app.max_bytes.max(1) as f64).clamp(0.0, 1.0);
        let bar_w = body.width.saturating_sub(2) as usize;
        let filled = (bar_w as f64 * ratio).round() as usize;
        let liked = app.lib.entries.values().filter(|e| e.liked).count();
        let sync = if crate::sync::available() {
            "Word-level lyric sync: on"
        } else {
            "Word-level lyric sync: off (run `itmp setup-sync`)"
        };
        let lines = vec![
            Line::from(Span::styled(
                format!(
                    " {} of {}  ·  {} songs  ·  {liked} liked",
                    fmt_mb(used),
                    fmt_mb(app.max_bytes),
                    app.lib.entries.len()
                ),
                fg(t.text),
            )),
            Line::from(vec![
                Span::raw(" "),
                Span::styled("━".repeat(filled), fg(t.accent)),
                Span::styled("━".repeat(bar_w.saturating_sub(filled)), fg(t.panel)),
            ]),
            Line::from(Span::styled(format!(" {}", app.dir.display()), fg(t.dim))),
            Line::from(Span::styled(format!(" {sync}"), fg(t.dim))),
        ];
        f.render_widget(Paragraph::new(lines), body);
        let by = Rect::new(body.x + 1, body.y + 4, body.width.saturating_sub(2), 1);
        let mut storage_btns = vec![
            (" −100 MB ".into(), pill(&t, false, t.accent), Some(ButtonAction::CacheDec)),
            (" +100 MB ".into(), pill(&t, false, t.accent), Some(ButtonAction::CacheInc)),
            (" Prune ".into(), pill(&t, false, t.accent), Some(ButtonAction::PruneCache)),
            (" Import ".into(), pill(&t, false, t.accent), Some(ButtonAction::Import)),
        ];
        if !crate::sync::available() {
            storage_btns.push((
                " Setup Whisper Sync ".into(),
                pill(&t, false, t.gold),
                Some(ButtonAction::SetupWhisperSync),
            ));
        }
        if !crate::surround::available() {
            storage_btns.push((
                " Setup AI 5.1 AC3 ".into(),
                pill(&t, false, t.gold),
                Some(ButtonAction::SetupSurround51),
            ));
        }
        button_row(f, &mut app.hits.buttons, by, storage_btns);

        // Content filter and picture quality
        f.render_widget(panel_fx(app, "Filter & display", false), rows[1]);
        let body = inner(rows[1]);
        let on = app.lib.censor;
        let sur_on = app.lib.surround_51;
        let (xf_secs, xf_smart) = (app.crossfade_secs() as usize, app.crossfade_smart());
        let xf_beat = app.crossfade_beatmatch();
        let xf_label = format!(
            " Crossfade {}●{} {} ",
            "━".repeat(xf_secs / 2),
            "─".repeat((crate::xfade::MAX_SECS as usize - xf_secs) / 2),
            app.crossfade_label()
        );
        button_row(
            f,
            &mut app.hits.buttons,
            Rect::new(body.x + 1, body.y, body.width.saturating_sub(2), 1),
            vec![
                (
                    if on { " Censor filter: ON " } else { " Censor filter: OFF " }.into(),
                    pill(&t, on, t.accent),
                    Some(ButtonAction::ToggleCensor),
                ),
                (
                    format!(" Sound: {} ", app.lib.censor_style.label()),
                    pill(&t, false, t.accent),
                    Some(ButtonAction::CensorStyle),
                ),
            ],
        );
        button_row(
            f,
            &mut app.hits.buttons,
            Rect::new(body.x + 1, body.y + 1, body.width.saturating_sub(2), 1),
            vec![
                (
                    if app.lib.hyper_auto_off { " Auto Hyper: OFF " } else { " Auto Hyper: ON " }.into(),
                    pill(&t, !app.lib.hyper_auto_off, t.gold),
                    Some(ButtonAction::ToggleHyperAuto),
                ),
                (
                    if sur_on { " AI 5.1 AC3: ON " } else { " AI 5.1 AC3: OFF " }.into(),
                    pill(&t, sur_on, t.accent),
                    Some(ButtonAction::ToggleSurround51),
                ),
            ],
        );
        button_row(
            f,
            &mut app.hits.buttons,
            Rect::new(body.x + 1, body.y + 2, body.width.saturating_sub(2), 1),
            vec![
                (" − ".into(), pill(&t, false, t.accent), Some(ButtonAction::CrossfadeStep(-1))),
                (xf_label, pill(&t, xf_secs > 0, t.accent), None),
                (" + ".into(), pill(&t, false, t.accent), Some(ButtonAction::CrossfadeStep(1))),
                (
                    if xf_smart { " Smart: ON " } else { " Smart: OFF " }.into(),
                    pill(&t, xf_smart, t.gold),
                    Some(ButtonAction::ToggleCrossfadeSmart),
                ),
                (
                    if xf_beat { " Beatmatch: ON " } else { " Beatmatch: OFF " }.into(),
                    pill(&t, xf_beat && xf_smart, t.gold),
                    Some(ButtonAction::ToggleCrossfadeBeatmatch),
                ),
            ],
        );
        let (eq_ms, fx_ms) = (app.eq_fade_ms(), app.fx_fade_ms());
        button_row(
            f,
            &mut app.hits.buttons,
            Rect::new(body.x + 1, body.y + 3, body.width.saturating_sub(2), 1),
            vec![
                (" − ".into(), pill(&t, false, t.accent), Some(ButtonAction::EqFadeStep(-1))),
                (format!(" EQ fade {} ", crate::fade_label(eq_ms)), pill(&t, eq_ms > 0, t.accent), None),
                (" + ".into(), pill(&t, false, t.accent), Some(ButtonAction::EqFadeStep(1))),
                (" − ".into(), pill(&t, false, t.accent), Some(ButtonAction::FxFadeStep(-1))),
                (format!(" FX fade {} ", crate::fade_label(fx_ms)), pill(&t, fx_ms > 0, t.gold), None),
                (" + ".into(), pill(&t, false, t.accent), Some(ButtonAction::FxFadeStep(1))),
            ],
        );
        let hyper_state = if app.lib.hyper_auto_off {
            String::new()
        } else if let Some(f) = &app.hyper_running {
            format!(" · Hyper: analyzing {}", f.rsplit('/').next().unwrap_or(f))
        } else {
            format!(" · Hyper: {} song plans ready", app.hyper_stats.0)
        };
        let images = format!(" Images: {}{hyper_state}", app.art.describe());
        f.render_widget(
            Paragraph::new(Span::styled(fit(&images, body.width as usize), fg(t.dim))),
            Rect::new(body.x, body.y + 4, body.width, 1),
        );

        // Scrobbling (Last.fm & ListenBrainz)
        let scrob_title = if !app.last_scrobble_note.is_empty() {
            format!("Scrobbling · {}", fit(&app.last_scrobble_note, 34))
        } else {
            "Scrobbling (Last.fm & ListenBrainz)".to_string()
        };
        f.render_widget(panel_fx(app, scrob_title, false), rows[2]);
        let sbody = inner(rows[2]);
        if sbody.height >= 2 {
            // Line 1: Last.fm
            let mut lfm_defs: Vec<(String, Style, Option<ButtonAction>)> = Vec::new();
            if app.scrobble.lastfm.is_connected() {
                let on = app.scrobble.lastfm.enabled;
                lfm_defs.push((
                    format!(
                        " Last.fm: {} ({}) ",
                        fit(&app.scrobble.lastfm.username, 14),
                        app.scrobble.lastfm.scrobbled_count
                    ),
                    bold(if on { t.accent } else { t.dim }),
                    None,
                ));
                lfm_defs.push((
                    if on { " ON " } else { " OFF " }.into(),
                    pill(&t, on, t.accent),
                    Some(ButtonAction::LastFmToggle),
                ));
                lfm_defs.push((
                    " Profile ".into(),
                    pill(&t, false, t.gold),
                    Some(ButtonAction::LastFmOpenProfile),
                ));
                if !app.scrobble.lastfm.pending.is_empty() {
                    lfm_defs.push((
                        format!(" Retry {} ", app.scrobble.lastfm.pending.len()),
                        pill(&t, true, t.gold),
                        Some(ButtonAction::FlushScrobbles),
                    ));
                }
                lfm_defs.push((
                    " Logout ".into(),
                    pill(&t, false, t.red),
                    Some(ButtonAction::LastFmLogout),
                ));
            } else {
                lfm_defs.push((" Last.fm ".into(), bold(t.text), None));
                lfm_defs.push((
                    " Connect Last.fm ".into(),
                    pill(&t, true, t.accent),
                    Some(ButtonAction::LastFmLoginPrompt),
                ));
                lfm_defs.push((
                    " Get API Key ".into(),
                    pill(&t, false, t.gold),
                    Some(ButtonAction::LastFmCreateKey),
                ));
            }
            button_row(
                f,
                &mut app.hits.buttons,
                Rect::new(sbody.x, sbody.y, sbody.width, 1),
                lfm_defs,
            );

            // Line 2: ListenBrainz
            let mut lb_defs: Vec<(String, Style, Option<ButtonAction>)> = Vec::new();
            if app.scrobble.listenbrainz.is_connected() {
                let on = app.scrobble.listenbrainz.enabled;
                lb_defs.push((
                    format!(
                        " ListenBrainz: {} ({}) ",
                        fit(&app.scrobble.listenbrainz.username, 14),
                        app.scrobble.listenbrainz.scrobbled_count
                    ),
                    bold(if on { t.accent } else { t.dim }),
                    None,
                ));
                lb_defs.push((
                    if on { " ON " } else { " OFF " }.into(),
                    pill(&t, on, t.accent),
                    Some(ButtonAction::ListenBrainzToggle),
                ));
                lb_defs.push((
                    " Profile ".into(),
                    pill(&t, false, t.gold),
                    Some(ButtonAction::ListenBrainzOpenProfile),
                ));
                if !app.scrobble.listenbrainz.pending.is_empty() {
                    lb_defs.push((
                        format!(" Retry {} ", app.scrobble.listenbrainz.pending.len()),
                        pill(&t, true, t.gold),
                        Some(ButtonAction::FlushScrobbles),
                    ));
                }
                lb_defs.push((
                    " Logout ".into(),
                    pill(&t, false, t.red),
                    Some(ButtonAction::ListenBrainzLogout),
                ));
            } else {
                lb_defs.push((" ListenBrainz ".into(), bold(t.text), None));
                lb_defs.push((
                    " Connect Token ".into(),
                    pill(&t, false, t.accent),
                    Some(ButtonAction::ListenBrainzLoginPrompt),
                ));
                lb_defs.push((
                    " Get Token ".into(),
                    pill(&t, false, t.gold),
                    Some(ButtonAction::ListenBrainzGetToken),
                ));
            }
            button_row(
                f,
                &mut app.hits.buttons,
                Rect::new(sbody.x, sbody.y + 1, sbody.width, 1),
                lb_defs,
            );
        }

        // Spotify
        f.render_widget(panel_fx(app, "Spotify", false), rows[3]);
        let mut defs = vec![(
            " + Link URL / CSV ".into(),
            pill(&t, true, t.accent),
            Some(ButtonAction::SpotifyAddUrl),
        )];
        if app.spotify.is_logged_in() {
            defs.push((format!(" {} ", app.spotify.display_name), fg(t.dim), None));
            defs.push((" Refresh ".into(), pill(&t, false, t.accent), Some(ButtonAction::SpotifyRefresh)));
            defs.push((" Logout ".into(), pill(&t, false, t.accent), Some(ButtonAction::SpotifyLogout)));
        } else {
            defs.push((" Log in ".into(), pill(&t, false, t.accent), Some(ButtonAction::SpotifyLoginPrompt)));
            defs.push((" Dashboard ".into(), pill(&t, false, t.accent), Some(ButtonAction::SpotifyDashboard)));
        }
        button_row(f, &mut app.hits.buttons, inner(rows[3]), defs);

        let list_area = rows[4];
        app.hits.settings_list = list_area;
        let focused = app.focus == Focus::Main;
        if let Some(col) = app.spotify_open_col.clone() {
            let w = list_area.width.saturating_sub(5) as usize;
            let tracks = app.spotify_tracks.clone();
            let items: Vec<ListItem> = tracks
                .iter()
                .map(|tr| {
                    let mark = if app.is_saved(&tr.title, &tr.artist, tr.duration_sec) {
                        "*"
                    } else {
                        " "
                    };
                    let title = fit(&tr.title, w.saturating_sub(10));
                    let artist = fit(&tr.artist, w.saturating_sub(10 + width(&title)));
                    ListItem::new(Line::from(vec![
                        Span::styled(format!("{mark} "), fg(t.accent)),
                        Span::styled(format!("{:>5}  ", duration(tr.duration_sec)), fg(t.dim)),
                        Span::styled(title, fg(t.bright)),
                        Span::styled(format!("  {artist}"), fg(t.warm)),
                    ]))
                })
                .collect();
            let widget = list(&t, items, panel_fx(app, format!("{} · {}", col.name, tracks.len()), focused));
            f.render_stateful_widget(widget, list_area, &mut app.spotify_track_state);
        } else if app.spotify_cols.is_empty() {
            empty_state(
                f,
                &t,
                list_area,
                panel_fx(app, "Linked playlists", focused),
                "No playlists linked",
                &format!("Link a public playlist, album or export file. OAuth redirect URI: {SPOTIFY_REDIRECT_URI}"),
            );
        } else {
            let items: Vec<ListItem> = app
                .spotify_cols
                .iter()
                .map(|c| {
                    ListItem::new(Line::from(vec![
                        Span::styled(format!("{}  ", c.name), bold(t.bright)),
                        Span::styled(format!("{} · {}", c.track_count, c.subtitle), fg(t.dim)),
                    ]))
                })
                .collect();
            let widget = list(&t, items, panel_fx(app, "Linked playlists", focused));
            f.render_stateful_widget(widget, list_area, &mut app.spotify_col_state);
        }
    }

    let Some(keys) = keys else { return };
    let groups: [(&str, &[(&str, &str)]); 3] = [
        (
            "Playback",
            &[
                ("Space", "play / pause"),
                ("n  b", "next / previous"),
                ("← →", "seek 5s (Shift: ±15s)"),
                ("+ - M", "volume / mute"),
                ("< > { }", "speed / pitch"),
                ("t  0", "link / reset speed+pitch"),
                ("g  G", "A-B loop step / clear"),
                ("T", "sleep timer (fade-out)"),
                ("f  e  w", "crossfade / EQ fade / FX fade time (Settings)"),
                ("z  r", "shuffle / repeat"),
                ("V  E", "Audio FX, EQ & Visualizer"),
                ("K  v", "Cinema / cycle visualizer"),
            ],
        ),
        (
            "Browse & QoL",
            &[
                (":  ^P", "Command Palette (search all)"),
                ("/  s", "search songs / Spotify"),
                ("F  ^F", "filter library live"),
                ("o  J", "cycle sort / jump to playing"),
                ("H  F1", "keybinds cheat sheet"),
                ("A  D", "artist page / downloads"),
                (",  1-5", "settings / switch tabs"),
                ("Tab Esc", "switch pane / back"),
            ],
        ),
        (
            "Library & lyrics",
            &[
                ("l  f", "like song / follow artist"),
                ("L  S", "show / re-sync lyrics"),
                ("[ ] \\", "nudge lyrics ∓50ms / reset"),
                ("?", "Genius explanation"),
                ("W  Q", "play next / add to queue"),
                ("Shift+↑/↓", "reorder queue (C clears)"),
                ("N  P", "new playlist / add to list"),
                ("d a i c", "del / get all / import / prune"),
            ],
        ),
    ];
    let mut lines = Vec::new();
    for (name, binds) in groups {
        lines.push(Line::from(Span::styled(format!(" {name}"), bold(t.accent))));
        for (k, d) in binds {
            lines.push(Line::from(vec![
                Span::styled(format!("  {k:<10}"), bold(t.gold)),
                Span::styled(d.to_string(), fg(t.text)),
            ]));
        }
        lines.push(Line::from(""));
    }
    f.render_widget(Paragraph::new(lines).block(panel_fx(app, "Keys", false)), keys);
}

fn settings_effects_tab(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    let fx = app.lib.effects;
    let preview_h = if area.height >= 24 { 9 } else { 0 };
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(8),
            Constraint::Length(preview_h),
        ])
        .split(area);

    // 1. Quick presets bar (all tasteful, non-rainbow studio presets)
    f.render_widget(panel_fx(app, "Presets", false), rows[0]);
    button_row(
        f,
        &mut app.hits.buttons,
        inner(rows[0]),
        vec![
            (
                " Minimal ".into(),
                pill(&t, fx.enabled_count() == 0, t.dim),
                Some(ButtonAction::EffectPreset(crate::effects::EffectPreset::Minimal)),
            ),
            (
                " Studio ".into(),
                pill(&t, false, t.accent),
                Some(ButtonAction::EffectPreset(crate::effects::EffectPreset::Studio)),
            ),
            (
                " Cinema ".into(),
                pill(&t, false, t.gold),
                Some(ButtonAction::EffectPreset(crate::effects::EffectPreset::Cinema)),
            ),
            (
                " Mono Console ".into(),
                pill(&t, fx.mono_studio, t.bright),
                Some(ButtonAction::EffectPreset(crate::effects::EffectPreset::MonoConsole)),
            ),
            (
                format!(" Theme: {} ", app.lib.theme_preset.label()),
                pill(&t, app.lib.theme_preset != crate::theme::ThemePreset::Auto, t.accent),
                Some(ButtonAction::CycleTheme),
            ),
            (
                format!(" Viz: {} ", app.lib.viz_mode.label()),
                pill(&t, false, t.warm),
                Some(ButtonAction::CycleVizMode),
            ),
        ],
    );

    // 2. Interactive Effects toggle list (2 rows per item: name + description)
    let list_area = rows[1];
    app.hits.settings_list = list_area;
    let desc_w = list_area.width.saturating_sub(6) as usize;
    let items: Vec<ListItem> = crate::effects::EffectId::ALL
        .iter()
        .map(|&id| {
            let on = fx.get(id);
            let badge = if on { "  ON  " } else { "  OFF " };
            let badge_style = if on {
                pill(&t, true, t.accent)
            } else {
                Style::default().fg(t.dim).bg(t.panel)
            };
            let line1 = Line::from(vec![
                Span::styled(badge, badge_style),
                Span::raw("  "),
                Span::styled(id.name(), if on { bold(t.bright) } else { fg(t.text) }),
            ]);
            let line2 = Line::from(Span::styled(
                format!("        {}", fit(id.description(), desc_w.saturating_sub(8))),
                fg(t.dim),
            ));
            ListItem::new(vec![line1, line2])
        })
        .collect();
    let focused = app.focus == Focus::Main;
    let widget = list(
        &t,
        items,
        panel_fx(app, "Effects (click or Enter to toggle)", focused),
    );
    f.render_stateful_widget(widget, list_area, &mut app.effects_state);

    // 3. Live interactive preview box
    if preview_h == 0 {
        return;
    }
    let prev_area = rows[2];
    f.render_widget(panel_fx(app, "Live Preview", false), prev_area);
    let pin = inner(prev_area);
    if pin.height < 4 || pin.width < 20 {
        return;
    }

    // Animated demo lyric + adlib responding live to Adlib FX, Floating Adlibs & Kinetic Lyrics
    let demo_words = [
        ("I", false),
        ("been", false),
        ("running", false),
        ("through", false),
        ("the", false),
        ("city", false),
        ("(yeah,", true),
        ("let's", true),
        ("go!)", true),
    ];
    let cycle = (app.viz.phase as f64 * 0.45) % 4.0;
    let lrc_words: Vec<crate::lyrics::LrcWord> = demo_words
        .iter()
        .enumerate()
        .map(|(i, &(txt, is_adlib))| {
            let start = if is_adlib {
                1.5 + (i.saturating_sub(6)) as f64 * 0.45
            } else {
                i as f64 * 0.38
            };
            crate::lyrics::LrcWord {
                text: txt.to_string(),
                start,
                end: start + 0.42,
                is_adlib,
            }
        })
        .collect();
    let preview_lines = render_active_lyric_words(app, &lrc_words, cycle, pin.width.saturating_sub(2) as usize);
    for (r, line) in preview_lines.into_iter().take(2).enumerate() {
        f.render_widget(
            Paragraph::new(line),
            Rect::new(pin.x + 1, pin.y + r as u16, pin.width.saturating_sub(2), 1),
        );
    }

    // Live mini visualizer at the bottom of preview
    let viz_y = pin.y + 3;
    let viz_h = pin.bottom().saturating_sub(viz_y);
    if viz_h >= 2 {
        crate::visualizer::render(
            f,
            &app.viz,
            app.lib.viz_mode,
            &t,
            Rect::new(pin.x + 1, viz_y, pin.width.saturating_sub(2), viz_h),
            fx.rainbow_spectrum,
        );
    }
}

// ---------------------------------------------------------------------------
// Lyrics
// ---------------------------------------------------------------------------

/// Greedy word wrap that returns word indices per row.
fn wrap_words(words: &[&str], max: usize) -> Vec<Vec<usize>> {
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut used = 0;
    for (i, w) in words.iter().enumerate() {
        let n = width(w);
        match rows.last_mut() {
            Some(row) if used + 1 + n <= max => {
                row.push(i);
                used += 1 + n;
            }
            _ => {
                rows.push(vec![i]);
                used = n;
            }
        }
    }
    rows
}

/// Characters of the current word that have been reached.
fn lit_chars(word: &crate::lyrics::LrcWord, pos: f64) -> usize {
    let frac = (pos - word.start) / (word.end - word.start).max(0.06);
    let n = word.text.chars().count();
    ((n as f64 * frac).ceil() as usize).clamp(1, n.max(1))
}

fn adlib_shimmer_color(app: &App, char_idx: usize, heat: f64) -> Color {
    let t = &app.theme;
    let wave = ((app.viz.phase * 3.4 - char_idx as f32 * 0.55).sin() * 0.5 + 0.5) as f64;
    if app.lib.effects.rainbow_spectrum {
        let hue = (app.viz.phase * 55.0 + char_idx as f32 * 22.0).rem_euclid(360.0);
        return crate::effects::hsv_to_rgb(hue, 0.78, (0.82 + heat as f32 * 0.18).min(1.0));
    }
    let shimmer = mix(t.gold, t.warm, wave * 0.65);
    mix(shimmer, t.bright, (heat * 0.55 + app.viz.bass as f64 * 0.25).clamp(0.0, 0.85))
}

fn push_styled_word(
    app: &App,
    word: &crate::lyrics::LrcWord,
    word_start_char: usize,
    pos: f64,
    spans: &mut Vec<Span<'static>>,
) {
    let t = &app.theme;
    let fx = app.lib.effects;

    if word.is_adlib && fx.adlib_fx {
        let waiting = mix(t.bg, t.gold, 0.36);
        // Never pre-light before the voice actually starts this adlib!
        if pos < word.start {
            spans.push(Span::styled(
                word.text.clone(),
                fg(waiting).add_modifier(Modifier::ITALIC),
            ));
            return;
        }
        let active_now = pos < word.end;
        let afterglow = if pos >= word.end {
            (1.0 - (pos - word.end) / 0.35).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let cut = if active_now {
            lit_chars(word, pos)
        } else {
            word.text.chars().count()
        };
        let bg_halo = if active_now || afterglow > 0.15 {
            let strength = if active_now {
                0.22 + app.viz.bass as f64 * 0.14
            } else {
                afterglow * 0.16
            };
            Some(mix(t.bg, t.gold, strength))
        } else {
            None
        };

        for (k, c) in word.text.chars().enumerate() {
            let color = if k < cut {
                let heat = if active_now {
                    1.0
                } else {
                    0.35 + afterglow * 0.65
                };
                adlib_shimmer_color(app, word_start_char + k, heat)
            } else {
                waiting
            };
            let mut st = bold(color).add_modifier(Modifier::ITALIC);
            if active_now && k < cut {
                st = st.add_modifier(Modifier::UNDERLINED);
            }
            if let Some(bg) = bg_halo {
                st = st.bg(bg);
            }
            spans.push(Span::styled(c.to_string(), st));
        }
        return;
    }

    let (sung, lit) = if word.is_adlib {
        (t.gold, t.gold)
    } else if fx.lyric_glow {
        (
            mix(t.bright, t.gold, app.viz.bass as f64 * 0.25),
            mix(t.accent, t.bright, app.viz.bass as f64 * 0.45),
        )
    } else {
        (t.bright, t.accent)
    };
    let waiting = mix(t.bg, sung, 0.38);
    let style = |c: Color| {
        let s = bold(c);
        if word.is_adlib {
            s.add_modifier(Modifier::ITALIC)
        } else {
            s
        }
    };
    // Wait completely unlit until the audio actually says this word!
    if pos < word.start {
        spans.push(Span::styled(word.text.clone(), style(waiting)));
        return;
    }
    if pos >= word.end {
        spans.push(Span::styled(word.text.clone(), style(sung)));
        return;
    }
    let cut = lit_chars(word, pos);
    let mut active_st = style(lit).add_modifier(Modifier::UNDERLINED);
    if fx.lyric_glow && !word.is_adlib {
        active_st = active_st.bg(mix(t.bg, t.accent, 0.14 + app.viz.bass as f64 * 0.14));
    }
    let head: String = word.text.chars().take(cut).collect();
    let tail: String = word.text.chars().skip(cut).collect();
    spans.push(Span::styled(head, active_st));
    if !tail.is_empty() {
        spans.push(Span::styled(tail, style(waiting)));
    }
}

fn word_char_offsets(words: &[crate::lyrics::LrcWord]) -> Vec<usize> {
    let mut starts = Vec::with_capacity(words.len());
    let mut at = 0;
    for w in words {
        starts.push(at);
        at += w.text.chars().count() + 1;
    }
    starts
}

fn render_active_lyric_words(
    app: &App,
    line_words: &[crate::lyrics::LrcWord],
    pos: f64,
    w: usize,
) -> Vec<Line<'static>> {
    let t = &app.theme;
    let fx = app.lib.effects;
    let has_main = line_words.iter().any(|x| !x.is_adlib);
    let has_adlib = line_words.iter().any(|x| x.is_adlib);
    let starts = word_char_offsets(line_words);

    // Floating Adlibs: split parenthesized adlibs onto an indented echo sub-line below the main bar.
    if fx.adlib_float && has_main && has_adlib {
        let main_indices: Vec<usize> = line_words
            .iter()
            .enumerate()
            .filter(|(_, x)| !x.is_adlib)
            .map(|(i, _)| i)
            .collect();
        let adlib_indices: Vec<usize> = line_words
            .iter()
            .enumerate()
            .filter(|(_, x)| x.is_adlib)
            .map(|(i, _)| i)
            .collect();

        let main_strs: Vec<&str> = main_indices
            .iter()
            .map(|&i| line_words[i].text.as_str())
            .collect();
        let mut out: Vec<Line<'static>> = wrap_words(&main_strs, w)
            .into_iter()
            .map(|row| {
                let mut spans = Vec::new();
                for (n, local_i) in row.into_iter().enumerate() {
                    if n > 0 {
                        spans.push(Span::raw(" "));
                    }
                    let orig = main_indices[local_i];
                    push_styled_word(app, &line_words[orig], starts[orig], pos, &mut spans);
                }
                Line::from(spans)
            })
            .collect();

        let adlib_active = adlib_indices
            .iter()
            .any(|&i| pos >= line_words[i].start && pos <= line_words[i].end + 0.25);
        let spark = if ((app.viz.phase * 4.0) as i32) % 2 == 0 { "*" } else { "+" };
        let adlib_strs: Vec<&str> = adlib_indices
            .iter()
            .map(|&i| line_words[i].text.as_str())
            .collect();
        let adlib_wrap = wrap_words(&adlib_strs, w.saturating_sub(6).max(8));
        for (ri, row) in adlib_wrap.into_iter().enumerate() {
            let mut spans = Vec::new();
            let prefix_color = if adlib_active { t.gold } else { t.dim };
            spans.push(Span::styled(
                if ri == 0 { "   └ " } else { "     " },
                fg(prefix_color),
            ));
            if fx.adlib_fx && adlib_active && ri == 0 {
                spans.push(Span::styled(format!("{spark} "), bold(adlib_shimmer_color(app, 0, 1.0))));
            }
            for (n, local_i) in row.into_iter().enumerate() {
                if n > 0 {
                    spans.push(Span::raw(" "));
                }
                let orig = adlib_indices[local_i];
                push_styled_word(app, &line_words[orig], starts[orig], pos, &mut spans);
            }
            if fx.adlib_fx && adlib_active && ri == 0 {
                spans.push(Span::styled(format!(" {spark}"), bold(adlib_shimmer_color(app, 9, 1.0))));
            }
            out.push(Line::from(spans));
        }
        return out;
    }

    let words: Vec<&str> = line_words.iter().map(|x| x.text.as_str()).collect();
    let spark = if ((app.viz.phase * 4.0) as i32) % 2 == 0 { "*" } else { "+" };

    wrap_words(&words, w)
        .into_iter()
        .map(|row| {
            let mut spans = Vec::new();
            for (n, i) in row.into_iter().enumerate() {
                if n > 0 {
                    spans.push(Span::raw(" "));
                }
                let word = &line_words[i];
                let starts_adlib = word.is_adlib
                    && fx.adlib_fx
                    && (i == 0 || !line_words[i - 1].is_adlib);
                let ends_adlib = word.is_adlib
                    && fx.adlib_fx
                    && (i + 1 == line_words.len() || !line_words[i + 1].is_adlib);
                let adlib_lit = word.is_adlib && pos >= word.start && pos <= word.end + 0.20;
                if starts_adlib && adlib_lit {
                    spans.push(Span::styled(
                        format!("{spark}"),
                        bold(adlib_shimmer_color(app, starts[i], 1.0)),
                    ));
                }
                push_styled_word(app, word, starts[i], pos, &mut spans);
                if ends_adlib && adlib_lit {
                    spans.push(Span::styled(
                        format!("{spark}"),
                        bold(adlib_shimmer_color(app, starts[i] + 5, 1.0)),
                    ));
                }
            }
            Line::from(spans)
        })
        .collect()
}

fn lyric_rows(app: &App, idx: usize, active: Option<usize>, pos: f64, w: usize) -> Vec<Line<'static>> {
    let t = &app.theme;
    let line = &app.lrc_lines[idx];
    if active == Some(idx) {
        return render_active_lyric_words(app, &line.words, pos, w);
    }
    let words: Vec<&str> = line.words.iter().map(|x| x.text.as_str()).collect();
    let plain = {
        let base = if app.lib.effects.lyric_spotlight {
            match active {
                Some(a) if idx < a => mix(t.bg, t.text, if a - idx == 1 { 0.34 } else { 0.22 }),
                Some(a) => mix(t.bg, t.text, (0.44 - 0.08 * (idx - a).saturating_sub(1) as f64).max(0.22)),
                None => mix(t.bg, t.text, 0.32),
            }
        } else {
            match active {
                Some(a) if idx < a => mix(t.bg, t.text, if a - idx == 1 { 0.55 } else { 0.40 }),
                Some(a) => mix(t.bg, t.text, (0.76 - 0.08 * (idx - a).saturating_sub(1) as f64).max(0.44)),
                None => mix(t.bg, t.text, 0.5),
            }
        };
        // While scrolling by hand, keep everything readable.
        if app.lyrics_scroll_offset != 0 {
            mix(t.bg, t.text, 0.65)
        } else {
            base
        }
    };
    let adlib_plain = mix(plain, t.gold, 0.45);
    wrap_words(&words, w)
        .into_iter()
        .map(|row| {
            let mut spans = Vec::new();
            for (n, i) in row.into_iter().enumerate() {
                if n > 0 {
                    spans.push(Span::raw(" "));
                }
                let word = &line.words[i];
                let st = if word.is_adlib && app.lib.effects.adlib_fx {
                    fg(adlib_plain).add_modifier(Modifier::ITALIC)
                } else {
                    fg(plain)
                };
                spans.push(Span::styled(word.text.clone(), st));
            }
            Line::from(spans)
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Full-Screen Procedural Kinetic Lyrics Cinema Stage
// ---------------------------------------------------------------------------

fn cinema_view(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    let current = app.player.current_file.clone();
    let cur_entry = app.current_track_entry().cloned();
    let sync_tag = if let (Some(file), false) = (&current, app.lrc_lines.is_empty()) {
        if app.lrc_lines.iter().any(|l| l.aligned) {
            ("● synced", t.accent)
        } else if app.aligner.is_pending(file) {
            ("~ syncing...", t.gold)
        } else if app.lrc_lines.iter().any(|l| l.audio_matched) {
            ("● audio-matched", t.accent)
        } else {
            ("○ estimated", t.dim)
        }
    } else {
        ("", t.dim)
    };

    let mut block = panel_fx(app, "Cinema", true);
    if !sync_tag.0.is_empty() {
        let sync_str = format!("{} ", sync_tag.0);
        let budget = area.width.saturating_sub(36) as usize;
        if let Some(ref e) = cur_entry {
            let ar = clean_artist_name(&e.artist);
            let (t_shown, a_shown) = if ar.is_empty() {
                (fit(&e.title, budget), String::new())
            } else {
                let t_max = (budget * 3 / 5).max(8);
                let ts = fit(&e.title, t_max);
                let rem = budget.saturating_sub(width(&ts) + 3);
                (ts, if rem >= 3 { fit(&ar, rem) } else { String::new() })
            };
            let tw = width(&t_shown) as u16;
            let aw = width(&a_shown) as u16;
            let sep_w: u16 = if aw > 0 { 3 } else { 0 };
            let total_right_w = 1 + tw + sep_w + aw + 2 + width(&sync_str) as u16;
            let start_x = area.right().saturating_sub(1 + total_right_w);
            let title_r = Rect::new(start_x + 1, area.y, tw, 1);
            let t_st = if rect_contains(title_r, app.mouse_pos.0, app.mouse_pos.1) {
                fg(t.accent).add_modifier(Modifier::UNDERLINED)
            } else {
                fg(t.text).add_modifier(Modifier::UNDERLINED)
            };
            app.hits.track_album_links.push((
                title_r,
                ar.clone(),
                e.title.clone(),
                e.album.clone(),
            ));
            let mut title_spans = vec![Span::raw(" "), Span::styled(t_shown, t_st)];
            if aw > 0 {
                let artist_r = Rect::new(start_x + 1 + tw + sep_w, area.y, aw, 1);
                let a_st = if rect_contains(artist_r, app.mouse_pos.0, app.mouse_pos.1) {
                    fg(t.bright).add_modifier(Modifier::UNDERLINED)
                } else {
                    fg(t.warm).add_modifier(Modifier::UNDERLINED)
                };
                app.hits.artist_links.push((artist_r, ar));
                title_spans.push(Span::styled(" — ", fg(t.faint)));
                title_spans.push(Span::styled(a_shown, a_st));
            }
            title_spans.push(Span::raw("  "));
            title_spans.push(Span::styled(sync_str, fg(sync_tag.1)));
            block = block.title(Line::from(title_spans).right_aligned());
        } else {
            block = block.title(
                Line::from(vec![
                    Span::styled(format!(" {}  ", fit("Play a song with lyrics", budget)), fg(t.dim)),
                    Span::styled(sync_str, fg(sync_tag.1)),
                ])
                .right_aligned(),
            );
        }
    }

    if app.lrc_lines.is_empty() {
        let (head, hint) = if current.is_some() {
            ("No synced lyrics for this track", "Press S to search lyrics · V for Visualizer · Esc to go back")
        } else {
            ("Cinema Kinetic Lyrics", "Play any track with synced lyrics, then press K")
        };
        empty_state(f, &t, area, block, head, hint);
        return;
    }

    f.render_widget(block, area);
    let body = inner(area);
    if body.height < 6 || body.width < 20 {
        return;
    }

    let pos = app.lyric_position();
    let hud_on = app.cinema.show_hud;
    let top_h = if hud_on { 1 } else { 0 };
    let bot_h = if hud_on && body.height >= 10 { 2 } else { 0 };

    if hud_on {
        let top_bar = Rect::new(body.x + 1, body.y, body.width.saturating_sub(2), 1);
        let mut x = top_bar.x;
        let auto_lbl = format!(" {} ", app.cinema.auto_vibe_name);
        if x + width(&auto_lbl) as u16 + 1 <= top_bar.right() {
            x += button(
                f,
                &mut app.hits.buttons,
                x,
                top_bar.y,
                &auto_lbl,
                pill(&t, true, t.gold),
                ButtonAction::CycleCinemaStyle,
            ) + 1;
        }
        let bg_lbl = if app.lib.effects.edit_backdrops {
            format!(" Scene: {} ", app.cinema.active_mood.label())
        } else {
            format!(" Shader: {} ", app.cinema.active_mood.label())
        };
        if x + width(&bg_lbl) as u16 + 1 <= top_bar.right() {
            x += button(
                f,
                &mut app.hits.buttons,
                x,
                top_bar.y,
                &bg_lbl,
                pill(&t, app.lib.effects.edit_backdrops, t.accent),
                ButtonAction::ToggleEditBackdrops,
            ) + 1;
        }
        if x + 5 <= top_bar.right() {
            x += button(
                f,
                &mut app.hits.buttons,
                x,
                top_bar.y,
                " ? ",
                pill(&t, app.show_hyper_info, t.accent),
                ButtonAction::ToggleHyperInfo,
            ) + 1;
        }
        let hud_lbl = " Hide HUD ";
        let back_lbl = " ← Exit ";
        let gpu_tag = app.cinema.gpu_label();
        let prop_tag = app.cinema.active_model_name.clone().unwrap_or_else(|| "No model".into());
        let fx_tag = app.cinema.active_fx.label();
        let amb_prefix = app
            .cinema
            .active_ambient
            .map(|a| format!("{} · ", a.label()))
            .unwrap_or_default();
        let sec_prefix = app.cinema.hyper_now().map(|(sec, _)| format!("⚡ {sec} · ")).unwrap_or_default();
        let cam_info = format!(
            "{sec_prefix}{amb_prefix}{prop_tag} · {fx_tag} · {gpu_tag} · {:>3}°  ",
            app.cinema.angle_degrees()
        );
        let right_w = width(&cam_info) as u16 + width(hud_lbl) as u16 + width(back_lbl) as u16 + 2;
        if top_bar.right().saturating_sub(x) >= right_w {
            let mut rx = top_bar.right().saturating_sub(right_w);
            let cw = width(&cam_info) as u16;
            f.render_widget(
                Paragraph::new(Span::styled(cam_info, fg(t.dim))),
                Rect::new(rx, top_bar.y, cw, 1),
            );
            rx += cw;
            rx += button(
                f,
                &mut app.hits.buttons,
                rx,
                top_bar.y,
                hud_lbl,
                pill(&t, false, t.dim),
                ButtonAction::ToggleCinemaHud,
            ) + 1;
            button(
                f,
                &mut app.hits.buttons,
                rx,
                top_bar.y,
                back_lbl,
                pill(&t, false, t.accent),
                ButtonAction::Home,
            );
        }
    }

    let canvas = Rect::new(
        body.x,
        body.y + top_h,
        body.width,
        body.height.saturating_sub(top_h + bot_h),
    );
    app.cinema.render(
        f,
        &t,
        &app.lib.effects,
        pos,
        app.viz.bass,
        app.viz.phase,
        canvas,
    );

    if bot_h >= 2 {
        let sub_y = body.bottom().saturating_sub(2);
        let active = app.lrc_lines.iter().rposition(|l| l.time_sec <= pos);
        if let Some(idx) = active {
            let sub = render_active_lyric_words(app, &app.lrc_lines[idx].words, pos, body.width.saturating_sub(4) as usize);
            if let Some(line) = sub.into_iter().next() {
                f.render_widget(
                    Paragraph::new(line.alignment(Alignment::Center)),
                    Rect::new(body.x + 2, sub_y, body.width.saturating_sub(4), 1),
                );
            }
        }
        let hint = " c: camera · i: backdrops · ?: Hyper plan · h: HUD · [/]: sync · K/Esc: exit ";
        f.render_widget(
            Paragraph::new(
                Line::from(Span::styled(fit(hint, body.width as usize), fg(t.dim)))
                    .alignment(Alignment::Center),
            ),
            Rect::new(body.x, body.bottom() - 1, body.width, 1),
        );
    }
    if app.show_hyper_info {
        hyper_info_panel(f, app, body);
    }
}

/// Explains what Hyper-Analyze does, and (once run) what it found in this song.
fn hyper_info_panel(f: &mut Frame, app: &mut App, body: Rect) {
    let t = app.theme;
    let w = 78u16.min(body.width.saturating_sub(2));
    let mut lines: Vec<Line> = vec![
        Line::from(Span::styled("What Hyper-Analyze does", bold(t.gold))),
        Line::from(Span::styled(
            "A slow, deep pass over the whole song (a few seconds) that plans the Cinema edit like a",
            fg(t.text),
        )),
        Line::from(Span::styled("music video editor would, instead of guessing line by line:", fg(t.text))),
        Line::from(""),
        Line::from(vec![Span::styled(" 1 Listens  ", bold(t.accent)), Span::styled("decodes the track: loudness, bass & every drum hit", fg(t.text))]),
        Line::from(vec![Span::styled(" 2 Beat grid ", bold(t.accent)), Span::styled("finds the tempo + downbeats; the camera pulses on real beats", fg(t.text))]),
        Line::from(vec![Span::styled(" 3 Structure ", bold(t.accent)), Span::styled("repeated lyrics = chorus; energy finds intro, build, drop, bridge", fg(t.text))]),
        Line::from(vec![Span::styled(" 4 Directs  ", bold(t.accent)), Span::styled("calm parts: slow moves, letterbox, light rays", fg(t.text))]),
        Line::from(vec![Span::styled("            ", fg(t.text)), Span::styled("drops & choruses: 180° turns, flashes, mirror, giant echo words", fg(t.text))]),
        Line::from(vec![Span::styled(" 5 Punches  ", bold(t.accent)), Span::styled("the word that lands on the hardest hit gets the impact", fg(t.text))]),
        Line::from(vec![Span::styled(" 6 Repeats  ", bold(t.accent)), Span::styled("every chorus replays its own choreography, like a real edit", fg(t.text))]),
        Line::from(vec![Span::styled(" 7 Flow     ", bold(t.accent)), Span::styled("reads each line's delivery: chopper / fast / melodic / chant, triplets", fg(t.text))]),
        Line::from(vec![Span::styled(" 8 Words    ", bold(t.accent)), Span::styled("rhymes glow gold, held notes shimmer, hook word becomes the echo", fg(t.text))]),
        Line::from(vec![Span::styled(" 9 Timing   ", bold(t.accent)), Span::styled("moves start ON a beat; shake & snap scale with section + flow", fg(t.text))]),
        Line::from(vec![Span::styled("10 Breaks   ", bold(t.accent)), Span::styled("instrumental gaps: the camera orbits and hits on every beat", fg(t.text))]),
        Line::from(vec![Span::styled("11 Look     ", bold(t.accent)), Span::styled("picks the song's own palette, background grade & camera feel", fg(t.text))]),
        Line::from(vec![Span::styled("            ", fg(t.text)), Span::styled("drops get strobes, split-screen grids & negative flashes", fg(t.text))]),
        Line::from(vec![Span::styled("12 Models   ", bold(t.accent)), Span::styled("builds new 3D models for objects the lyrics name (truck, dog…)", fg(t.text))]),
        Line::from(vec![Span::styled("            ", fg(t.text)), Span::styled("drop your own word.obj in the models folder to use it", fg(t.text))]),
        Line::from(""),
        Line::from(Span::styled(
            "Runs automatically before songs play (Settings → Auto Hyper-Analyze). y re-runs it.",
            fg(t.dim),
        )),
        Line::from(Span::styled("Batch: itmp hyper-analyze all", fg(t.dim))),
    ];
    if let Some((_, note)) = app.cinema.hyper_now() {
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled("Right now: ", bold(t.gold)),
            Span::styled(fit(note, w.saturating_sub(16) as usize), fg(t.bright)),
        ]));
    }
    if let Some(plan) = &app.cinema.hyper {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled("What it found in this song", bold(t.gold))));
        for s in &plan.summary {
            lines.push(Line::from(Span::styled(fit(&format!(" • {s}"), w.saturating_sub(4) as usize), fg(t.bright))));
        }
    } else if app.hyper_running.is_some() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled("Analyzing this song right now…", bold(t.accent))));
    } else {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            if app.lib.hyper_auto_off {
                "Not analyzed — turn on Settings → Auto Hyper-Analyze (or press y)"
            } else {
                "Analyzing in the background — it'll kick in within a second or two"
            },
            bold(t.accent),
        )));
    }
    lines.push(Line::from(Span::styled("Esc / Y / ? to close", fg(t.dim))));
    let h = (lines.len() as u16 + 2).min(body.height.saturating_sub(1));
    let r = Rect::new(body.x + (body.width.saturating_sub(w)) / 2, body.y + (body.height.saturating_sub(h)) / 2, w, h);
    f.render_widget(Clear, r);
    f.render_widget(overlay(&t, "⚡ Hyper-Analyze".into(), t.gold), r);
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner(r));
}

// ---------------------------------------------------------------------------
// Visualizer + 10-Band Graphic Equalizer view
// ---------------------------------------------------------------------------

fn visualizer_view(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    let uw_row = area.height >= 26 && app.lib.dsp.tone == crate::dsp::ToneFilter::Underwater;
    let dsp_h = if area.height >= 24 { 4 + uw_row as u16 } else { 0 };
    let eq_h = if area.height >= 30 {
        15
    } else if area.height >= 22 {
        12
    } else {
        area.height / 2
    };
    let split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(7),
            Constraint::Length(dsp_h),
            Constraint::Length(eq_h),
        ])
        .split(area);

    // 1. Live Visualizer panel
    let viz_area = split[0];
    let now_label = app
        .current_track_entry()
        .map(|e| {
            let ar = clean_artist_name(&e.artist);
            if ar.is_empty() {
                e.title.clone()
            } else {
                format!("{} — {}", e.title, ar)
            }
        })
        .unwrap_or_else(|| "Play a track to drive the visualizer".into());
    let viz_block = panel_fx(app, "Visualizer", true).title(
        Line::from(Span::styled(
            format!(" {} ", fit(&now_label, viz_area.width.saturating_sub(24) as usize)),
            fg(t.dim),
        ))
        .right_aligned(),
    );
    f.render_widget(viz_block, viz_area);

    let v_in = inner(viz_area);
    if v_in.height >= 3 && v_in.width >= 16 {
        let top_bar = Rect::new(v_in.x + 1, v_in.y, v_in.width.saturating_sub(2), 1);
        let mut x = top_bar.x;
        for mode in crate::visualizer::VizMode::ALL {
            let label = format!(" {} ", mode.label());
            let active = app.lib.viz_mode == mode;
            if x + width(&label) as u16 + 1 <= top_bar.right() {
                x += button(
                    f,
                    &mut app.hits.buttons,
                    x,
                    top_bar.y,
                    &label,
                    pill(&t, active, t.accent),
                    ButtonAction::VizMode(mode),
                ) + 1;
            }
        }
        // Subtle bass energy meter on the right of the mode bar
        let meter_w = 10usize;
        if top_bar.right().saturating_sub(x) >= (meter_w + 8) as u16 {
            let filled = ((app.viz.bass * meter_w as f32).round() as usize).min(meter_w);
            let line = Line::from(vec![
                Span::styled("bass ", fg(t.dim)),
                Span::styled("█".repeat(filled), fg(t.accent)),
                Span::styled("░".repeat(meter_w - filled), fg(t.faint)),
            ]);
            let mx = top_bar.right().saturating_sub((meter_w + 5) as u16);
            f.render_widget(Paragraph::new(line), Rect::new(mx, top_bar.y, (meter_w + 5) as u16, 1));
        }

        let canvas = Rect::new(
            v_in.x + 1,
            v_in.y + 1,
            v_in.width.saturating_sub(2),
            v_in.height.saturating_sub(1),
        );
        crate::visualizer::render(
            f,
            &app.viz,
            app.lib.viz_mode,
            &t,
            canvas,
            app.lib.effects.rainbow_spectrum,
        );
    }

    // 1b. Real-Time Audio DSP Rack & One-Click Vibes
    if dsp_h > 0 {
        let dsp_area = split[1];
        let dsp = app.lib.dsp;
        let dsp_status = dsp.badge().unwrap_or_else(|| "Bypass".into());
        let dsp_block = panel_fx(app, "Audio FX & Vibes", false).title(
            Line::from(Span::styled(
                format!(" {dsp_status} "),
                if dsp.is_active() { bold(t.gold) } else { fg(t.dim) },
            ))
            .right_aligned(),
        );
        f.render_widget(dsp_block, dsp_area);
        let d_in = inner(dsp_area);
        if d_in.height >= 2 && d_in.width >= 24 {
            // Row 0: Individual live DSP processors
            button_row(
                f,
                &mut app.hits.buttons,
                Rect::new(d_in.x + 1, d_in.y, d_in.width.saturating_sub(2), 1),
                vec![
                    (
                        " 5.1 AC3 ".into(),
                        pill(&t, app.lib.surround_51, t.accent),
                        Some(ButtonAction::ToggleSurround51),
                    ),
                    (
                        format!(" d Reverb: {} ", dsp.reverb.label()),
                        pill(&t, dsp.reverb != crate::dsp::ReverbMode::Off, t.accent),
                        Some(ButtonAction::CycleReverb),
                    ),
                    (
                        " 8 8D ".into(),
                        pill(&t, dsp.spatial_8d, t.gold),
                        Some(ButtonAction::Toggle8D),
                    ),
                    (
                        format!(" w Stereo: {} ", dsp.stereo.label()),
                        pill(&t, dsp.stereo != crate::dsp::StereoMode::Normal, t.accent),
                        Some(ButtonAction::CycleStereo),
                    ),
                    (
                        format!(" f Tone: {} ", dsp.tone.label()),
                        pill(&t, dsp.tone != crate::dsp::ToneFilter::Clean, t.warm),
                        Some(ButtonAction::CycleToneFilter),
                    ),
                    (
                        " c Karaoke ".into(),
                        pill(&t, dsp.vocal_cut, t.gold),
                        Some(ButtonAction::ToggleVocalCut),
                    ),
                    (
                        " u Norm ".into(),
                        pill(&t, dsp.normalize, t.accent),
                        Some(ButtonAction::ToggleNormalize),
                    ),
                    (
                        " Reset ".into(),
                        pill(&t, false, t.dim),
                        Some(ButtonAction::DspReset),
                    ),
                ],
            );
            if uw_row && d_in.height >= 3 {
                // Row 2: Underwater controls
                button_row(
                    f,
                    &mut app.hits.buttons,
                    Rect::new(d_in.x + 1, d_in.y + 2, d_in.width.saturating_sub(2), 1),
                    vec![
                        ("Underwater: ".into(), fg(t.dim), None),
                        (" − ".into(), pill(&t, false, t.accent), Some(ButtonAction::UwCutoff(-1))),
                        (format!(" Muffle {} Hz ", dsp.uw_cutoff_hz), pill(&t, true, t.warm), None),
                        (" + ".into(), pill(&t, false, t.accent), Some(ButtonAction::UwCutoff(1))),
                        (" − ".into(), pill(&t, false, t.accent), Some(ButtonAction::UwWarmth(-1))),
                        (format!(" Warmth +{} dB ", dsp.uw_warmth_db), pill(&t, dsp.uw_warmth_db > 0, t.warm), None),
                        (" + ".into(), pill(&t, false, t.accent), Some(ButtonAction::UwWarmth(1))),
                    ],
                );
            }
            // Row 1: One-click Audio Vibes
            let mut vibe_btns: Vec<(String, Style, Option<ButtonAction>)> =
                vec![("Vibes: ".into(), fg(t.dim), None)];
            for vibe in crate::dsp::AudioVibe::ALL {
                vibe_btns.push((
                    format!(" {} ", vibe.short_label()),
                    pill(&t, false, t.gold),
                    Some(ButtonAction::AudioVibe(vibe)),
                ));
            }
            button_row(
                f,
                &mut app.hits.buttons,
                Rect::new(d_in.x + 1, d_in.y + 1, d_in.width.saturating_sub(2), 1),
                vibe_btns,
            );
        }
    }

    // 2. 10-Band Graphic Equalizer panel
    let eq_area = split[2];
    let eq = app.lib.eq;
    let status_text = if !eq.enabled {
        "OFF".to_string()
    } else {
        format!("ON · {}", eq.active_preset_name())
    };
    let eq_block = panel_fx(app, "Equalizer", false).title(
        Line::from(Span::styled(
            format!(" {status_text} "),
            if eq.is_active() { bold(t.accent) } else { fg(t.dim) },
        ))
        .right_aligned(),
    );
    f.render_widget(eq_block, eq_area);

    let e_in = inner(eq_area);
    if e_in.height < 6 || e_in.width < 32 {
        return;
    }

    // Row 0: ON/OFF, Reset, and Presets
    let mut x = e_in.x + 1;
    let y = e_in.y;
    x += button(
        f,
        &mut app.hits.buttons,
        x,
        y,
        if eq.enabled { " EQ ON " } else { " EQ OFF " },
        pill(&t, eq.enabled, t.accent),
        ButtonAction::ToggleEq,
    ) + 1;
    x += button(
        f,
        &mut app.hits.buttons,
        x,
        y,
        " Reset ",
        pill(&t, false, t.warm),
        ButtonAction::EqReset,
    ) + 2;

    let active_preset = eq.active_preset_index();
    for (idx, preset) in crate::eq::PRESETS.iter().enumerate() {
        let label = format!(" {} ", preset.name);
        let w = width(&label) as u16;
        if x + w >= e_in.right() {
            break;
        }
        let is_on = eq.enabled && active_preset == Some(idx);
        x += button(
            f,
            &mut app.hits.buttons,
            x,
            y,
            &label,
            pill(&t, is_on, t.gold),
            ButtonAction::EqPreset(idx),
        ) + 1;
    }

    // Rows 2..bottom-2: 10 vertical dB sliders with +12 / 0 / -12 scale
    let slider_top = e_in.y + 3;
    let slider_bottom = e_in.bottom().saturating_sub(2);
    if slider_bottom <= slider_top + 1 {
        return;
    }
    let slider_h = slider_bottom - slider_top;
    let mid_row = slider_top + slider_h / 2;

    // dB scale on left (5 chars wide)
    let scale_x = e_in.x + 1;
    f.render_widget(
        Paragraph::new(Span::styled("+12", fg(t.dim))),
        Rect::new(scale_x, slider_top, 4, 1),
    );
    f.render_widget(
        Paragraph::new(Span::styled("  0", fg(t.dim))),
        Rect::new(scale_x, mid_row, 4, 1),
    );
    f.render_widget(
        Paragraph::new(Span::styled("-12", fg(t.dim))),
        Rect::new(scale_x, slider_bottom - 1, 4, 1),
    );

    let grid_x = scale_x + 5;
    let grid_w = e_in.right().saturating_sub(grid_x + 1);
    let col_w = (grid_w / crate::eq::BANDS as u16).max(3);
    let total_grid_w = col_w * crate::eq::BANDS as u16;
    let start_x = grid_x + (grid_w.saturating_sub(total_grid_w)) / 2;

    for band in 0..crate::eq::BANDS {
        let gain = eq.gains[band];
        let selected = app.eq_band == band;
        let bx = start_x + band as u16 * col_w;
        let center_x = bx + col_w / 2;

        // Value readout above slider
        let db_str = if gain > 0.05 {
            format!("+{:.0}", gain)
        } else if gain < -0.05 {
            format!("{:.0}", gain)
        } else {
            "0".to_string()
        };
        let db_style = if !eq.enabled {
            fg(t.faint)
        } else if selected {
            bold(t.bright)
        } else if gain > 0.05 {
            fg(t.accent)
        } else if gain < -0.05 {
            fg(t.warm)
        } else {
            fg(t.dim)
        };
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(db_str, db_style)).alignment(Alignment::Center)),
            Rect::new(bx, slider_top.saturating_sub(1), col_w, 1),
        );

        // Slider hit area covers the full column height for effortless clicking/dragging/scrolling
        let hit_rect = Rect::new(bx, slider_top, col_w, slider_h);
        app.hits.eq_sliders.push((hit_rect, band));

        // Map gain (-12..+12) to row index (slider_h-1..0)
        let norm = ((gain - crate::eq::MIN_DB) / (crate::eq::MAX_DB - crate::eq::MIN_DB)).clamp(0.0, 1.0);
        let thumb_off = ((1.0 - norm) * (slider_h - 1) as f64).round() as u16;
        let thumb_y = slider_top + thumb_off;

        for r in slider_top..slider_bottom {
            let (glyph, style) = if r == thumb_y {
                let c = if !eq.enabled {
                    t.dim
                } else if selected {
                    t.bright
                } else if gain > 0.05 {
                    t.accent
                } else if gain < -0.05 {
                    t.warm
                } else {
                    t.text
                };
                ("██", Style::default().fg(c).add_modifier(Modifier::BOLD))
            } else if eq.enabled && gain > 0.05 && r > thumb_y && r <= mid_row {
                ("||", fg(mix(t.accent, t.gold, 0.25)))
            } else if eq.enabled && gain < -0.05 && r >= mid_row && r < thumb_y {
                ("||", fg(mix(t.warm, t.red, 0.25)))
            } else if r == mid_row {
                ("──", fg(t.faint))
            } else {
                ("│ ", fg(if selected { t.dim } else { t.faint }))
            };
            let draw_x = center_x.saturating_sub(1).max(bx);
            f.render_widget(
                Paragraph::new(Span::styled(glyph, style)),
                Rect::new(draw_x, r, 2.min(bx + col_w - draw_x), 1),
            );
        }

        // Frequency label below slider
        let lbl_style = if selected {
            Style::default()
                .fg(t.accent)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else {
            fg(t.dim)
        };
        f.render_widget(
            Paragraph::new(
                Line::from(Span::styled(crate::eq::LABELS[band], lbl_style))
                    .alignment(Alignment::Center),
            ),
            Rect::new(bx, slider_bottom, col_w, 1),
        );
    }

    // Bottom hint line
    if e_in.bottom() > slider_bottom + 1 {
        let hint = " ←/→ band · ↑/↓ ±1 dB · d reverb · 8 8D · w stereo · f tone · c karaoke · u norm · p EQ preset · v viz ";
        f.render_widget(
            Paragraph::new(Span::styled(fit(hint, e_in.width as usize), fg(t.dim))),
            Rect::new(e_in.x, e_in.bottom() - 1, e_in.width, 1),
        );
    }
}

fn lyrics_view(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    let current = app.player.current_file.clone();

    // When playing a song outside the dedicated Visualizer view, show a live
    // audio-reactive Visualizer strip right above the synced lyrics (or fill the
    // pane when the song has no synced lyrics).
    let show_strip =
        app.lib.effects.mini_viz && current.is_some() && !matches!(app.view, View::Visualizer);
    let lyrics_area = if show_strip && !app.lrc_lines.is_empty() && area.height >= 16 {
        let split = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(7), Constraint::Min(8)])
            .split(area);
        let viz_box = split[0];
        let vblock = panel_fx(app, "Visualizer", false);
        f.render_widget(vblock, viz_box);
        // Clickable mode + EQ pills on the top border of the mini visualizer
        let mode_lbl = format!(" {} ", app.lib.viz_mode.label());
        let eq_lbl = " EQ ";
        let total_w = width(&mode_lbl) as u16 + width(eq_lbl) as u16 + 3;
        if viz_box.width > total_w + 14 {
            let mx = viz_box.right().saturating_sub(total_w);
            let w1 = button(
                f,
                &mut app.hits.buttons,
                mx,
                viz_box.y,
                &mode_lbl,
                pill(&t, false, t.accent),
                ButtonAction::CycleVizMode,
            );
            button(
                f,
                &mut app.hits.buttons,
                mx + w1 + 1,
                viz_box.y,
                eq_lbl,
                pill(&t, app.lib.eq.is_active(), t.gold),
                ButtonAction::OpenVisualizer,
            );
        }
        let vin = inner(viz_box);
        crate::visualizer::render(
            f,
            &app.viz,
            app.lib.viz_mode,
            &t,
            vin,
            app.lib.effects.rainbow_spectrum,
        );
        split[1]
    } else {
        area
    };

    app.hits.lyrics_area = lyrics_area;
    let mut block = panel_fx(app, "Lyrics", false);
    if let (Some(file), false) = (&current, app.lrc_lines.is_empty()) {
        let aligned = app.lrc_lines.iter().any(|l| l.aligned);
        let audio_matched = app.lrc_lines.iter().any(|l| l.audio_matched);
        let (mut state, color) = if aligned {
            ("● synced".to_string(), t.accent)
        } else if app.aligner.is_pending(file) {
            ("~ syncing to audio...".to_string(), t.gold)
        } else if audio_matched {
            ("● audio-matched".to_string(), t.accent)
        } else {
            ("○ estimated".to_string(), t.dim)
        };
        let offset = app.current_track_entry().map(|e| e.lrc_offset_ms).unwrap_or(0);
        if offset != 0 {
            state.push_str(&format!("  {:+.2}s", offset as f64 / 1000.0));
        }
        block = block.title(Line::from(Span::styled(format!(" {state} "), fg(color))).right_aligned());
    }

    if app.lrc_lines.is_empty() {
        if show_strip && lyrics_area.height >= 8 {
            let vblock = panel_fx(app, "Visualizer", false).title(
                Line::from(Span::styled(
                    format!(" {} · no lyrics ", app.lib.viz_mode.label()),
                    fg(t.dim),
                ))
                .right_aligned(),
            );
            f.render_widget(vblock, lyrics_area);
            let vin = inner(lyrics_area);
            let viz_rect = Rect::new(
                vin.x + 1,
                vin.y,
                vin.width.saturating_sub(2),
                vin.height.saturating_sub(1),
            );
            crate::visualizer::render(
                f,
                &app.viz,
                app.lib.viz_mode,
                &t,
                viz_rect,
                app.lib.effects.rainbow_spectrum,
            );
            let hint = " v: style · V: EQ & Studio · S: fetch lyrics ";
            f.render_widget(
                Paragraph::new(
                    Line::from(Span::styled(fit(hint, vin.width as usize), fg(t.dim)))
                        .alignment(Alignment::Center),
                ),
                Rect::new(vin.x, vin.bottom().saturating_sub(1), vin.width, 1),
            );
            return;
        }
        let (head, hint) = if current.is_some() {
            ("No synced lyrics", "Press S to search again")
        } else {
            ("Lyrics", "Play a song to see them here")
        };
        empty_state(f, &t, lyrics_area, block, head, hint);
        return;
    }
    f.render_widget(block, lyrics_area);

    let body = Rect::new(
        lyrics_area.x + 3,
        lyrics_area.y + 1,
        lyrics_area.width.saturating_sub(6),
        lyrics_area.height.saturating_sub(2),
    );
    if body.width < 8 || body.height < 2 {
        return;
    }
    let w = body.width.saturating_sub(4) as usize;
    let pos = app.lyric_position();
    let active = app.lrc_lines.iter().rposition(|l| l.time_sec <= pos);
    let last = app.lrc_lines.len() - 1;
    let focus = (active.unwrap_or(0) as isize + app.lyrics_scroll_offset).clamp(0, last as isize) as usize;

    // Long instrumental gaps get progress dots so the screen doesn't look stuck.
    let dots = |idx: usize| -> Option<Line<'static>> {
        let next = app.lrc_lines.get(idx + 1)?.time_sec;
        let sung_until = app.lrc_lines[idx].words.iter().map(|x| x.end).fold(0.0, f64::max);
        if active != Some(idx) || next - sung_until < 5.0 || pos < sung_until {
            return None;
        }
        let done = (((pos - sung_until) / (next - sung_until)) * 4.0) as usize;
        let (dot_ch, dot_col) = if app.lib.effects.lyric_glow {
            let ch = if app.viz.bass > 0.55 { "◆ " } else { "● " };
            (ch, mix(t.accent, t.gold, app.viz.bass as f64))
        } else {
            ("● ", t.accent)
        };
        Some(Line::from(vec![
            Span::styled(dot_ch.repeat(done.min(4)), fg(dot_col)),
            Span::styled("· ".repeat(4 - done.min(4)), fg(t.dim)),
        ]))
    };

    let block_of = |idx: usize| {
        let mut rows = lyric_rows(app, idx, active, pos, w);
        rows.extend(dots(idx));
        rows
    };

    // The focused line sits about a third of the way down.
    let focus_rows = block_of(focus);
    let anchor = ((body.height as usize) / 3)
        .min((body.height as usize).saturating_sub(focus_rows.len()));
    let mut rows: Vec<(Option<usize>, Line<'static>)> = Vec::new();
    for idx in (0..focus).rev() {
        if rows.len() >= anchor {
            break;
        }
        rows.push((None, Line::from("")));
        for line in block_of(idx).into_iter().rev() {
            rows.push((Some(idx), line));
        }
    }
    rows.truncate(anchor);
    while rows.len() < anchor {
        rows.push((None, Line::from("")));
    }
    rows.reverse();
    for (n, idx) in (focus..=last).enumerate() {
        if rows.len() >= body.height as usize {
            break;
        }
        let block = if n == 0 { focus_rows.clone() } else { block_of(idx) };
        rows.extend(block.into_iter().map(|l| (Some(idx), l)));
        rows.push((None, Line::from("")));
    }
    rows.truncate(body.height as usize);

    let (mx, my) = app.mouse_pos;
    let over = rect_contains(lyrics_area, mx, my);
    for (n, (idx, mut line)) in rows.into_iter().enumerate() {
        let y = body.y + n as u16;
        if let Some(idx) = idx {
            app.hits
                .lyrics_rows
                .push((y, idx, app.lrc_lines[idx].time_sec));
            if over && my == y {
                if active != Some(idx) {
                    for span in &mut line.spans {
                        span.style = span.style.fg(t.bright).add_modifier(Modifier::UNDERLINED);
                    }
                }
                let x = body.x + line.width() as u16 + 1;
                let r = Rect::new(x, y, 3, 1);
                if r.right() <= body.right() {
                    app.hits.lyric_help_btns.push((r, idx));
                    line.spans.push(Span::raw(" "));
                    line.spans.push(Span::styled(
                        "[?]",
                        pill(&t, rect_contains(r, mx, my), t.gold).fg(if rect_contains(r, mx, my) {
                            t.bg
                        } else {
                            t.gold
                        }),
                    ));
                }
            }
        }
        if app.lib.effects.lyric_spotlight && idx.is_some() && active == idx {
            let rail_c = mix(t.accent, t.bright, app.viz.bass as f64 * 0.45);
            f.render_widget(
                Paragraph::new(Span::styled("│", bold(rail_c))),
                Rect::new(body.x.saturating_sub(2), y, 1, 1),
            );
        }
        f.render_widget(Paragraph::new(line), Rect::new(body.x, y, body.width, 1));
    }

    if app.lyrics_scroll_offset != 0 && lyrics_area.width >= 20 && lyrics_area.height >= 5 {
        let label = " <- Back to now ";
        let x = lyrics_area.x + lyrics_area.width.saturating_sub(width(label) as u16) / 2;
        let y = lyrics_area.bottom().saturating_sub(2);
        f.render_widget(Clear, Rect::new(x, y, width(label) as u16, 1));
        button(f, &mut app.hits.buttons, x, y, label, pill(&t, true, t.accent), ButtonAction::LyricsReturn);
    }
}

// ---------------------------------------------------------------------------
// Player bar
// ---------------------------------------------------------------------------

fn player_bar(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    app.hits.controls_bar = area;
    let mut block = panel_fx(app, "", false);
    let show_status = app.busy
        || app.active_job.is_some()
        || (!app.status.is_empty() && app.status_at.elapsed() < Duration::from_secs(5));
    if show_status {
        let max = area.width.saturating_sub(6) as usize;
        block = block.title(Span::styled(
            format!(" {} ", fit(&app.status, max)),
            fg(t.gold),
        ));
    }
    // Right-aligned top border telemetry: active DSP, A-B loop, Sleep timer, Live BPM pulse & VU meter
    if area.width >= 56 {
        let playing = app.pb.active && !app.pb.paused;
        let mut right_spans: Vec<Span<'static>> = Vec::new();
        if let Some(cur) = app.current_track_entry() {
            if let Some(st) = app.song_streams_for(&cur.title, &cur.artist, cur.source_id.as_deref()) {
                let lbl = streams::fmt_now_playing(&st, area.width >= 104);
                if !lbl.is_empty() {
                    let color = match st.source {
                        streams::StreamSource::Spotify => t.accent,
                        streams::StreamSource::YouTubeMusic => t.dim,
                    };
                    right_spans.push(Span::styled(format!(" {lbl} "), fg(color)));
                }
            }
        }
        if let Some(ab) = app.ab_loop.badge() {
            right_spans.push(Span::styled(format!(" {ab} "), bold(t.gold)));
        }
        if let Some(sleep) = app.sleep_timer.badge() {
            right_spans.push(Span::styled(format!(" {sleep} "), bold(t.warm)));
        }
        if app.lib.effects.live_bpm && app.current_track_entry().is_some() {
            if let Some(raw_bpm) = app.viz.spectrum.as_ref().and_then(|s| s.bpm) {
                let adj = ((raw_bpm as f64) * app.lib.tune.speed).round() as u16;
                let pulse = if playing && app.viz.bass > 0.56 {
                    bold(t.bright)
                } else if playing {
                    fg(t.accent)
                } else {
                    fg(t.dim)
                };
                right_spans.push(Span::styled(format!(" ● {adj} BPM "), pulse));
            }
        }
        if app.lib.effects.vu_meter && app.pb.active {
            let energy: f32 = if playing {
                let avg = app.viz.levels.iter().sum::<f32>() / app.viz.levels.len() as f32;
                (avg * 0.65 + app.viz.bass * 0.55).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let peak = if playing {
                app.viz.peaks.iter().copied().fold(0.0f32, f32::max).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let cells = 12usize;
            let filled = ((energy * cells as f32).round() as usize).min(cells);
            let peak_i = ((peak * (cells.saturating_sub(1)) as f32).round() as usize).min(cells - 1);
            right_spans.push(Span::styled(" VU ", fg(t.dim)));
            for i in 0..cells {
                let u = i as f32 / (cells - 1) as f32;
                let zone_c = if u > 0.80 {
                    t.red
                } else if u > 0.58 {
                    t.gold
                } else {
                    t.accent
                };
                if i < filled {
                    right_spans.push(Span::styled("█", fg(zone_c)));
                } else if peak > 0.06 && i == peak_i {
                    right_spans.push(Span::styled("│", bold(t.bright)));
                } else {
                    right_spans.push(Span::styled("░", fg(t.faint)));
                }
            }
            right_spans.push(Span::raw(" "));
        }
        if !right_spans.is_empty() {
            block = block.title(Line::from(right_spans).right_aligned());
        }
    }
    f.render_widget(block, area);
    let body = inner(area);
    if body.height < 2 || body.width < 40 {
        return;
    }
    let row = Rect::new(body.x + 1, body.y, body.width.saturating_sub(2), 1);

    let playing = app.pb.active && !app.pb.paused;
    let liked = app.current_track_entry().map(|e| e.liked).unwrap_or(false);

    // Transport, centred.
    let repeat = match app.repeat {
        RepeatMode::One => " repeat 1 ",
        _ => " repeat ",
    };
    let toggle = |on: bool| if on { bold(t.accent) } else { fg(t.faint) };
    let transport = [
        (" shuffle ", toggle(app.shuffle), ButtonAction::Shuffle),
        (" << ", fg(t.text), ButtonAction::Prev),
        (
            if playing { "  ||  " } else { "  >   " },
            Style::default().fg(t.bg).bg(t.accent).add_modifier(Modifier::BOLD),
            ButtonAction::PlayPause,
        ),
        (" >> ", fg(t.text), ButtonAction::Next),
        (repeat, toggle(app.repeat != RepeatMode::Off), ButtonAction::Repeat),
    ];
    let t_w: u16 = transport.iter().map(|(l, _, _)| width(l) as u16 + 1).sum();

    // Extras, right aligned. Drop the wordy ones on narrow terminals.
    let volume = (app.player.volume as usize + 6) / 12;
    let wide = row.width >= 124;
    let mut extras: Vec<(String, Style, Option<ButtonAction>)> = vec![(
        " ♥ ".into(),
        if liked { bold(t.gold) } else { fg(t.faint) },
        Some(ButtonAction::Like),
    )];
    let queue_active = app.show_queue_pane || matches!(app.view, View::Queue);
    if row.width >= 104 {
        extras.push((
            " ≡ Queue ".into(),
            toggle(queue_active),
            Some(ButtonAction::ToggleQueuePane),
        ));
    }
    if wide {
        extras.push((" Lyrics ".into(), toggle(app.show_lyrics_pane), Some(ButtonAction::ToggleLyrics)));
    }
    extras.push((" − ".into(), fg(t.text), Some(ButtonAction::VolDown)));
    if wide {
        extras.push(("━".repeat(volume.min(8)), fg(t.accent), None));
        extras.push(("─".repeat(8 - volume.min(8)), fg(t.faint), None));
    }
    let vol_label = if app.muted_volume.is_some() || app.player.volume == 0 {
        " mute".to_string()
    } else {
        format!(" {:>3}%", app.player.volume)
    };
    extras.push((
        vol_label,
        if app.muted_volume.is_some() { bold(t.red) } else { fg(t.dim) },
        Some(ButtonAction::ToggleMute),
    ));
    extras.push((" + ".into(), fg(t.text), Some(ButtonAction::VolUp)));
    let e_w: u16 = extras.iter().map(|(l, _, _)| width(l) as u16).sum();

    let centre = row.x + row.width.saturating_sub(t_w) / 2;
    let right = row.right().saturating_sub(e_w).max(row.x);
    let tx = centre.min(right.saturating_sub(t_w + 1)).max(row.x);
    let mut x = tx;
    for (label, style, action) in transport {
        let lw = width(label) as u16;
        if x.saturating_add(lw) > right {
            break;
        }
        x = x.saturating_add(button(f, &mut app.hits.buttons, x, row.y, label, style, action) + 1);
    }
    let mut x = right;
    for (label, style, action) in extras {
        let w = width(&label) as u16;
        if x.saturating_add(w) > row.right() {
            break;
        }
        match action {
            Some(a) => {
                button(f, &mut app.hits.buttons, x, row.y, &label, style, a);
            }
            None => f.render_widget(Paragraph::new(Span::styled(label, style)), Rect::new(x, row.y, w, 1)),
        }
        x = x.saturating_add(w);
    }

    // Now playing, left (song title clicks straight to its Album/EP/Single; artist clicks to Artist).
    let space = tx.saturating_sub(row.x + 2) as usize;
    // Keep room for the censor tag.
    let room = space.saturating_sub(if app.lib.censor { 12 } else { 0 });
    let cur_playing = app.current_track_entry().cloned();
    let line = match cur_playing {
        Some(e) => {
            let vinyl = if app.lib.effects.vinyl_spin {
                const SPIN: [&str; 4] = ["| ", "/ ", "- ", "\\ "];
                let idx = if playing {
                    ((app.viz.phase * 1.6 * app.lib.tune.speed as f32) as usize) % SPIN.len()
                } else {
                    0
                };
                SPIN[idx]
            } else {
                ""
            };
            let vinyl_w = width(vinyl);
            let title_room = room.saturating_sub(vinyl_w);
            let title = fit(&e.title, title_room);
            let title_w = width(&title);
            let clean_ar = clean_artist_name(&e.artist);
            let left = title_room.saturating_sub(title_w + 2);
            let artist = if left > 3 && !clean_ar.is_empty() {
                fit(&clean_ar, left)
            } else {
                String::new()
            };
            let artist_w = width(&artist);

            let title_x = row.x + vinyl_w as u16;
            let title_r = Rect::new(title_x, row.y, title_w as u16, 1);
            let title_style = if title_w > 0 {
                app.hits.track_album_links.push((
                    title_r,
                    clean_ar.clone(),
                    e.title.clone(),
                    e.album.clone(),
                ));
                if rect_contains(title_r, app.mouse_pos.0, app.mouse_pos.1) {
                    bold(t.accent).add_modifier(Modifier::UNDERLINED)
                } else {
                    bold(t.bright).add_modifier(Modifier::UNDERLINED)
                }
            } else {
                bold(t.bright)
            };

            let artist_style = if artist_w > 0 {
                let artist_x = title_x + title_w as u16 + 2;
                let artist_r = Rect::new(artist_x, row.y, artist_w as u16, 1);
                app.hits.artist_links.push((artist_r, clean_ar));
                if rect_contains(artist_r, app.mouse_pos.0, app.mouse_pos.1) {
                    fg(t.bright).add_modifier(Modifier::UNDERLINED)
                } else {
                    fg(t.warm).add_modifier(Modifier::UNDERLINED)
                }
            } else {
                fg(t.warm)
            };

            let tag = match (app.lib.censor, app.lrc_lines.is_empty()) {
                (false, _) => Span::raw(""),
                (true, false) => Span::styled("  clean", fg(t.accent)),
                (true, true) => Span::styled("  uncensored", bold(t.red)),
            };
            Line::from(vec![
                Span::styled(vinyl, bold(t.accent)),
                Span::styled(title, title_style),
                Span::raw("  "),
                Span::styled(artist, artist_style),
                tag,
            ])
        }
        None => Line::from(Span::styled(fit("Nothing playing", room), fg(t.dim))),
    };
    f.render_widget(Paragraph::new(line), Rect::new(row.x, row.y, space as u16, 1));

    // Progress line.
    let has = app.pb.dur > 0.1 && app.current_track_entry().is_some();
    let now = format!("{:>5} ", if has { fmt_time(app.smooth_pos) } else { "0:00".into() });
    let end = format!(" {:<5}", if has { fmt_time(app.pb.dur) } else { "–:––".into() });
    let bar_x = row.x + width(&now) as u16;
    let bar_w = row.width.saturating_sub((width(&now) + width(&end)) as u16);
    let ratio = if has {
        (app.smooth_pos / app.pb.dur).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let filled = ((bar_w.saturating_sub(1)) as f64 * ratio).round() as usize;
    let total_cells = bar_w as usize;
    let ab_a_col = if has {
        app.ab_loop.a.map(|a| ((a / app.pb.dur).clamp(0.0, 1.0) * (total_cells.saturating_sub(1)) as f64).round() as usize)
    } else {
        None
    };
    let ab_b_col = if has {
        app.ab_loop.b.map(|b| ((b / app.pb.dur).clamp(0.0, 1.0) * (total_cells.saturating_sub(1)) as f64).round() as usize)
    } else {
        None
    };
    let in_ab = |i: usize| matches!((ab_a_col, ab_b_col), (Some(a), Some(b)) if i >= a && i <= b);

    let y = body.y + 1;
    let bar = if app.lib.effects.waveform_bar
        && has
        && app.viz.spectrum.as_ref().is_some_and(|s| !s.waveform.is_empty())
    {
        const WAVE_GLYPHS: [char; 8] = ['─', '─', '─', '━', '▄', '▄', '█', '█'];
        let spec = app.viz.spectrum.as_ref().unwrap();
        let mut spans = Vec::with_capacity(total_cells + 3);
        spans.push(Span::styled(now, fg(t.dim)));
        let denom = total_cells.saturating_sub(1).max(1) as f32;
        for i in 0..total_cells {
            if ab_a_col == Some(i) {
                spans.push(Span::styled("[", bold(t.gold)));
                continue;
            }
            if ab_b_col == Some(i) {
                spans.push(Span::styled("]", bold(t.gold)));
                continue;
            }
            let u = i as f32 / denom;
            let amp = spec.waveform_at(u);
            let g_idx = ((amp * 7.2).round() as usize).clamp(0, 7);
            if i == filled {
                let head = if playing && app.viz.bass > 0.58 { "█" } else { "│" };
                let hc = if playing {
                    mix(t.gold, t.bright, 0.45 + app.viz.bass as f64 * 0.55)
                } else {
                    t.bright
                };
                spans.push(Span::styled(head, bold(hc)));
            } else if i < filled {
                let c = if app.lib.effects.rainbow_spectrum {
                    let hue = (app.viz.phase * 36.0 + u * 220.0).rem_euclid(360.0);
                    crate::effects::hsv_to_rgb(hue, 0.85, 0.92)
                } else if app.lib.effects.progress_spark {
                    let p = i as f64 / filled.max(1) as f64;
                    if p < 0.65 {
                        mix(t.accent, t.gold, p / 0.65)
                    } else {
                        mix(t.gold, t.bright, (p - 0.65) / 0.35)
                    }
                } else {
                    t.accent
                };
                spans.push(Span::styled(WAVE_GLYPHS[g_idx].to_string(), fg(c)));
            } else {
                let c = if in_ab(i) {
                    mix(t.dim, t.gold, 0.55)
                } else {
                    mix(t.faint, t.dim, amp as f64 * 0.55)
                };
                spans.push(Span::styled(WAVE_GLYPHS[g_idx].to_string(), fg(c)));
            }
        }
        spans.push(Span::styled(end, fg(t.dim)));
        Line::from(spans)
    } else if app.lib.effects.progress_spark && has {
        let mut spans = Vec::with_capacity(total_cells + 4);
        spans.push(Span::styled(now, fg(t.dim)));
        let denom = filled.max(1) as f64;
        for i in 0..total_cells {
            if ab_a_col == Some(i) {
                spans.push(Span::styled("[", bold(t.gold)));
            } else if ab_b_col == Some(i) {
                spans.push(Span::styled("]", bold(t.gold)));
            } else if i == filled {
                let head = if playing && app.viz.bass > 0.62 {
                    "█"
                } else if playing && app.viz.bass > 0.32 {
                    "◆"
                } else {
                    "●"
                };
                let head_color = if playing {
                    mix(t.gold, t.bright, 0.45 + app.viz.bass as f64 * 0.55)
                } else {
                    t.bright
                };
                spans.push(Span::styled(head, bold(head_color)));
            } else if i < filled {
                let u = i as f64 / denom;
                let c = if app.lib.effects.rainbow_spectrum {
                    let hue = (app.viz.phase * 36.0 + u as f32 * 220.0).rem_euclid(360.0);
                    crate::effects::hsv_to_rgb(hue, 0.85, 0.90)
                } else if u < 0.65 {
                    mix(t.accent, t.gold, u / 0.65)
                } else {
                    mix(t.gold, t.bright, (u - 0.65) / 0.35)
                };
                spans.push(Span::styled("━", fg(c)));
            } else {
                spans.push(Span::styled("─", fg(if in_ab(i) { t.gold } else { t.faint })));
            }
        }
        spans.push(Span::styled(end, fg(t.dim)));
        Line::from(spans)
    } else {
        let mut spans = Vec::with_capacity(total_cells + 3);
        spans.push(Span::styled(now, fg(t.dim)));
        for i in 0..total_cells {
            if ab_a_col == Some(i) {
                spans.push(Span::styled("[", bold(t.gold)));
            } else if ab_b_col == Some(i) {
                spans.push(Span::styled("]", bold(t.gold)));
            } else if i == filled {
                spans.push(Span::styled("●", bold(if has { t.bright } else { t.faint })));
            } else if i < filled {
                spans.push(Span::styled("━", fg(t.accent)));
            } else {
                spans.push(Span::styled("─", fg(if in_ab(i) { t.gold } else { t.faint })));
            }
        }
        spans.push(Span::styled(end, fg(t.dim)));
        Line::from(spans)
    };
    f.render_widget(Paragraph::new(bar), Rect::new(row.x, y, row.width, 1));
    app.hits.progress_bar = Rect::new(bar_x.saturating_sub(1), y, bar_w + 2, 1);

    tune_row(f, app, area);
}

/// Speed and pitch controls, set into the bottom border of the player.
fn tune_row(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    let tune = app.lib.tune;
    let value = |changed: bool| if changed { bold(t.accent) } else { fg(t.dim) };
    let tuned = tune.speed != 1.0 || tune.semitones != 0.0;
    let step = fg(t.faint);
    let mut defs: Vec<(String, Style, Option<ButtonAction>)> = vec![
        (" − ".into(), step, Some(ButtonAction::Speed(false))),
        (tune.speed_label(), value(tune.speed != 1.0), None),
        (" + ".into(), step, Some(ButtonAction::Speed(true))),
        (" ".into(), fg(t.dim), None),
        (" − ".into(), step, Some(ButtonAction::Pitch(false))),
        (tune.pitch_label(), value(tune.semitones != 0.0), None),
        (" + ".into(), step, Some(ButtonAction::Pitch(true))),
    ];
    if tuned {
        defs.extend([
            (
                if tune.linked { " linked " } else { " unlinked " }.into(),
                fg(if tune.linked { t.dim } else { t.gold }),
                Some(ButtonAction::ToggleTuneLink),
            ),
            (" reset ".into(), fg(t.dim), Some(ButtonAction::ResetTune)),
        ]);
    }
    defs.push(("  ·  ".into(), fg(t.faint), None));
    let defs_tail = [
        (
            if let Some(fx) = app.lib.dsp.badge() {
                format!(" FX: {} ", fit(&fx, 14))
            } else if app.lib.eq.is_active() {
                format!(" EQ: {} ", app.lib.eq.active_preset_name())
            } else {
                " EQ/FX ".into()
            },
            pill(
                &t,
                matches!(app.view, View::Visualizer) || app.lib.eq.is_active() || app.lib.dsp.is_active(),
                t.gold,
            ),
            Some(ButtonAction::OpenVisualizer),
        ),
        (" ".into(), fg(t.dim), None),
        (
            {
                let cur_pending = app
                    .player
                    .current_file
                    .as_deref()
                    .is_some_and(|f| app.surround_encoder.is_pending(f));
                if app.lib.surround_51 && app.player.playing_surround {
                    " 5.1 AC3 ".into()
                } else if app.lib.surround_51 && cur_pending {
                    " 5.1… ".into()
                } else if app.lib.surround_51 {
                    " 5.1 ON ".into()
                } else {
                    " 5.1 ".into()
                }
            },
            pill(&t, app.lib.surround_51, t.accent),
            Some(ButtonAction::ToggleSurround51),
        ),
        (" ".into(), fg(t.dim), None),
        (
            if app.ab_loop.is_active() {
                " A-B ● ".into()
            } else if app.ab_loop.a.is_some() {
                " A… ".into()
            } else {
                " A-B ".into()
            },
            pill(&t, app.ab_loop.a.is_some(), t.accent),
            Some(ButtonAction::StepAbLoop),
        ),
        (" ".into(), fg(t.dim), None),
        (
            app.sleep_timer
                .badge()
                .map(|b| format!(" {b} "))
                .unwrap_or_else(|| " zZ ".into()),
            pill(&t, app.sleep_timer.is_active(), t.warm),
            Some(ButtonAction::CycleSleepTimer),
        ),
    ];
    defs.extend(defs_tail);
    let total: u16 = defs.iter().map(|(l, _, _)| width(l) as u16).sum();
    if area.height < 4 || total + 2 > area.width {
        return;
    }
    let y = area.bottom() - 1;
    let mut x = area.x + (area.width - total) / 2;
    for (label, style, action) in defs {
        let w = width(&label) as u16;
        match action {
            Some(a) => {
                button(f, &mut app.hits.buttons, x, y, &label, style, a);
            }
            None => f.render_widget(Paragraph::new(Span::styled(label, style)), Rect::new(x, y, w, 1)),
        }
        x += w;
    }
}

// ---------------------------------------------------------------------------
// Overlays
// ---------------------------------------------------------------------------

fn overlay<'a>(t: &Theme, title: String, color: Color) -> Block<'a> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(fg(color))
        .style(Style::default().bg(t.bg).fg(t.text))
        .title(Span::styled(format!(" {title} "), bold(color)))
}

fn downloads_menu(f: &mut Frame, app: &mut App, header: Rect) {
    let t = app.theme;
    let screen = f.area();
    let recent = app.recent_downloaded_tracks(10);
    let mut pending: Vec<(String, bool)> = Vec::new();
    if let Some(job) = &app.active_job {
        pending.push((job.label(), true));
    }
    pending.extend(app.jobs.iter().take(4).map(|j| (j.label(), false)));
    let more = app.jobs.len().saturating_sub(4);

    let w = 56u16.min(screen.width.saturating_sub(2));
    let extra = if pending.is_empty() {
        0
    } else {
        pending.len() + 1 + (more > 0) as usize
    };
    let h = ((recent.len().max(1) + extra + 2) as u16).min(screen.height.saturating_sub(4));
    let x = app.hits.dl_btn.right().saturating_sub(w).min(screen.width.saturating_sub(w));
    let r = Rect::new(x, header.bottom(), w, h);
    app.hits.dl_dropdown = r;
    f.render_widget(Clear, r);
    f.render_widget(overlay(&t, "Downloads".into(), t.gold), r);
    let body = inner(r);
    let wide = body.width as usize;

    let mut y = body.y;
    for (label, active) in &pending {
        if y >= body.bottom() {
            return;
        }
        let mark = if *active { "↓" } else { "·" };
        let line = Span::styled(
            fit(&format!(" {mark} {label}"), wide),
            if *active { bold(t.gold) } else { fg(t.dim) },
        );
        f.render_widget(Paragraph::new(line), Rect::new(body.x, y, body.width, 1));
        y += 1;
    }
    if more > 0 {
        let line = Span::styled(format!("   and {more} more"), fg(t.dim));
        f.render_widget(Paragraph::new(line), Rect::new(body.x, y, body.width, 1));
        y += 1;
    }
    if !pending.is_empty() {
        let rule = Span::styled("─".repeat(wide), fg(t.faint));
        f.render_widget(Paragraph::new(rule), Rect::new(body.x, y, body.width, 1));
        y += 1;
    }
    if recent.is_empty() {
        let line = Span::styled(" No downloaded songs yet", fg(t.dim));
        f.render_widget(Paragraph::new(line), Rect::new(body.x, y, body.width, 1));
        return;
    }
    let (mx, my) = app.mouse_pos;
    for (file, title, artist, size) in recent {
        if y >= body.bottom() {
            break;
        }
        let size = fmt_mb(size);
        let left = wide.saturating_sub(width(&size) + 6);
        let label = if artist.is_empty() {
            title
        } else {
            format!("{title} — {artist}")
        };
        let label = fit(&label, left);
        let pad = left.saturating_sub(width(&label));
        let play = Rect::new(body.x, y, body.width.saturating_sub(4), 1);
        let del = Rect::new(body.right().saturating_sub(4), y, 3, 1);
        let line = Line::from(vec![
            Span::styled(
                format!(" {label}{}", " ".repeat(pad)),
                if rect_contains(play, mx, my) {
                    bold(t.accent)
                } else {
                    fg(t.text)
                },
            ),
            Span::styled(format!(" {size}"), fg(t.dim)),
        ]);
        f.render_widget(Paragraph::new(line), Rect::new(body.x, y, body.width, 1));
        let del_style = if rect_contains(del, mx, my) {
            pill(&t, true, t.red)
        } else {
            fg(t.red)
        };
        f.render_widget(Paragraph::new(Span::styled(" x ", del_style)), del);
        app.hits.dl_play_rows.push((play, file.clone()));
        app.hits.dl_del_btns.push((del, file));
        y += 1;
    }
}

fn input_modal(f: &mut Frame, app: &mut App) {
    let t = app.theme;
    let (title, prompt) = match &app.input_mode {
        InputMode::Import => ("Import music", "Link, export .csv, or a file/folder path".to_string()),
        InputMode::SpotifyClientId => (
            "Spotify login",
            format!("Client ID (redirect URI {SPOTIFY_REDIRECT_URI})"),
        ),
        InputMode::SpotifyAddUrl => ("Link Spotify", "Playlist/album URL or .csv/.json path".to_string()),
        InputMode::LastFmCreds => (
            "Connect Last.fm",
            "Paste: <api_key> <shared_secret>  (last.fm/api/account/create)".to_string(),
        ),
        InputMode::ListenBrainzToken => (
            "Connect ListenBrainz",
            "Paste your User Token  (listenbrainz.org/settings)".to_string(),
        ),
        InputMode::NewPlaylist => ("New playlist", "Name".to_string()),
        _ => return,
    };
    let screen = f.area();
    let w = 70u16.min(screen.width.saturating_sub(4));
    let r = Rect::new(
        (screen.width.saturating_sub(w)) / 2,
        screen.height.saturating_sub(6) / 2,
        w,
        6u16.min(screen.height),
    );
    app.hits.modal = r;
    f.render_widget(Clear, r);
    let room = w.saturating_sub(7) as usize;
    let n = app.input_buf.chars().count();
    let shown: String = app.input_buf.chars().skip(n.saturating_sub(room)).collect();
    let lines = vec![
        Line::from(Span::styled(format!(" {prompt}"), fg(t.dim))),
        Line::from(""),
        Line::from(Span::styled(format!(" > {shown}|"), bold(t.bright))),
    ];
    f.render_widget(
        Paragraph::new(lines).block(overlay(&t, title.into(), t.accent)),
        r,
    );
}

fn genius_popup(f: &mut Frame, app: &mut App) {
    let t = app.theme;
    let Some(pop) = app.genius_popup.clone() else {
        return;
    };
    let screen = f.area();
    let w = 72u16.min(screen.width.saturating_sub(4));
    let h = 20u16.min(screen.height.saturating_sub(4));
    let r = Rect::new(
        (screen.width.saturating_sub(w)) / 2,
        (screen.height.saturating_sub(h)) / 2,
        w,
        h,
    );
    app.hits.popup_rect = r;
    f.render_widget(Clear, r);

    let mut lines = vec![
        Line::from(Span::styled(format!(" “{}”", pop.lyric_line), bold(t.accent))),
        Line::from(""),
    ];
    if !pop.fragment.is_empty() && pop.fragment != pop.lyric_line {
        lines.push(Line::from(Span::styled(
            format!(" {}", pop.fragment.replace('\n', " / ")),
            fg(t.gold),
        )));
        lines.push(Line::from(""));
    }
    for para in pop.explanation.lines() {
        lines.push(Line::from(Span::styled(format!(" {para}"), fg(t.text))));
    }
    if !pop.url.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(format!(" {}", pop.url), fg(t.dim))));
    }
    let title = fit(&format!("Genius · {}", pop.song_title), w.saturating_sub(16) as usize);
    f.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(overlay(&t, title, t.gold)),
        r,
    );
    button(
        f,
        &mut app.hits.buttons,
        r.right().saturating_sub(11),
        r.y,
        " Esc x ",
        pill(&t, true, t.gold),
        ButtonAction::ClosePopup,
    );
}

/// Fuzzy-searchable Command Palette (`:` or `Ctrl+P`) to trigger any DSP vibe, theme, effect, or QoL action.
fn command_palette(f: &mut Frame, app: &mut App) {
    if !matches!(app.input_mode, InputMode::CommandPalette) {
        return;
    }
    let t = app.theme;
    let screen = f.area();
    let w = 72u16.min(screen.width.saturating_sub(4));
    let h = 18u16.min(screen.height.saturating_sub(4));
    if w < 28 || h < 8 {
        return;
    }
    let r = Rect::new(
        (screen.width.saturating_sub(w)) / 2,
        (screen.height.saturating_sub(h)) / 2,
        w,
        h,
    );
    app.hits.modal = r;
    f.render_widget(Clear, r);

    let entries = app.palette_entries();
    let count = entries.len();
    let sel = app
        .palette_state
        .selected()
        .unwrap_or(0)
        .min(count.saturating_sub(1));

    let block = overlay(
        &t,
        format!("Command Palette · {count} actions"),
        t.accent,
    );
    f.render_widget(block, r);
    button(
        f,
        &mut app.hits.buttons,
        r.right().saturating_sub(11),
        r.y,
        " Esc x ",
        pill(&t, false, t.dim),
        ButtonAction::ClosePopup,
    );

    let body = inner(r);
    let room = body.width.saturating_sub(6) as usize;
    let q_shown = if app.input_buf.is_empty() {
        "Type to search vibes, DSP, themes, effects, sleep, sort…".to_string()
    } else {
        format!("{}|", fit(&app.input_buf, room))
    };
    let q_style = if app.input_buf.is_empty() {
        fg(t.dim)
    } else {
        bold(t.bright)
    };
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" › ", bold(t.accent)),
            Span::styled(q_shown, q_style),
        ]))
        .style(Style::default().bg(t.panel)),
        Rect::new(body.x + 1, body.y, body.width.saturating_sub(2), 1),
    );

    let list_y = body.y + 2;
    let vis_rows = body.bottom().saturating_sub(list_y + 1) as usize;
    if vis_rows == 0 {
        return;
    }
    if entries.is_empty() {
        f.render_widget(
            Paragraph::new(Span::styled("  No matching commands", fg(t.dim))),
            Rect::new(body.x + 1, list_y, body.width.saturating_sub(2), 1),
        );
    } else {
        let start = if sel >= vis_rows {
            sel + 1 - vis_rows
        } else {
            0
        };
        let label_room = body.width.saturating_sub(14) as usize;
        for (row_i, (cat, label, action)) in entries.iter().skip(start).take(vis_rows).enumerate() {
            let idx = start + row_i;
            let row_rect = Rect::new(body.x + 1, list_y + row_i as u16, body.width.saturating_sub(2), 1);
            let is_sel = idx == sel;
            let cat_c = match cat.as_str() {
                "STATS" => t.accent,
                "SCROB" => t.warm,
                "VIBE" => t.gold,
                "DSP" => t.warm,
                "THEME" => t.accent,
                "VIZ" | "CINE" => t.gold,
                "FX" => t.accent,
                _ => t.dim,
            };
            let bg = if is_sel { t.select } else { t.bg };
            let line = Line::from(vec![
                Span::styled(if is_sel { " > " } else { "   " }, bold(t.accent).bg(bg)),
                Span::styled(format!("{cat:<5} "), bold(cat_c).bg(bg)),
                Span::styled(
                    fit(label, label_room),
                    if is_sel { bold(t.bright).bg(bg) } else { fg(t.text).bg(bg) },
                ),
            ]);
            f.render_widget(Paragraph::new(line).style(Style::default().bg(bg)), row_rect);
            app.hits.buttons.push((row_rect, *action));
        }
    }

    // Bottom hint
    let hint = " ↑/↓ move · Enter run · click item · Esc close ";
    f.render_widget(
        Paragraph::new(Span::styled(fit(hint, body.width as usize), fg(t.dim))),
        Rect::new(body.x + 1, body.bottom() - 1, body.width.saturating_sub(2), 1),
    );
}

/// Floating Keybinds & Features Cheat Sheet (`F1` or `H`).
fn help_popup(f: &mut Frame, app: &mut App) {
    if !app.show_help {
        return;
    }
    let t = app.theme;
    let screen = f.area();
    let w = 78u16.min(screen.width.saturating_sub(4));
    let h = 23u16.min(screen.height.saturating_sub(4));
    if w < 36 || h < 12 {
        return;
    }
    let r = Rect::new(
        (screen.width.saturating_sub(w)) / 2,
        (screen.height.saturating_sub(h)) / 2,
        w,
        h,
    );
    app.hits.popup_rect = r;
    f.render_widget(Clear, r);

    f.render_widget(overlay(&t, "itmp Shortcuts & Studio Guide".into(), t.accent), r);
    button(
        f,
        &mut app.hits.buttons,
        r.right().saturating_sub(11),
        r.y,
        " Esc x ",
        pill(&t, true, t.accent),
        ButtonAction::ClosePopup,
    );

    let body = inner(r);
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(body);

    let left_groups: [(&str, &[(&str, &str)]); 2] = [
        (
            "Playback & QoL",
            &[
                (":  Ctrl+P", "Fuzzy Command Palette"),
                ("Space", "Play / pause"),
                ("n  b", "Next / previous track"),
                ("← →", "Seek ±5s (Shift: ±15s)"),
                ("+ -  M", "Volume / mute toggle"),
                ("g  G", "A-B loop step / clear"),
                ("T", "Sleep timer (5s fade)"),
                ("f  e  w", "Crossfade, EQ fade & FX fade times (in Settings; also :palette)"),
                ("z  r", "Shuffle / repeat"),
                ("< > { }", "Speed & pitch control"),
                ("t  0", "Link / reset tune"),
            ],
        ),
        (
            "Library & Queue",
            &[
                ("F  Ctrl+F", "Filter library live"),
                ("o", "Cycle sort order"),
                ("J", "Jump to playing track"),
                ("W  Q", "Play next / append queue"),
                ("U", "Toggle Spotify Queue panel"),
                ("Shift+↑/↓ d C", "Reorder / remove / clear Q"),
                ("/  s", "Search songs / Spotify"),
            ],
        ),
    ];
    let right_groups: [(&str, &[(&str, &str)]); 2] = [
        (
            "Audio FX & Visuals",
            &[
                ("V  E", "Audio FX, EQ & Visualizer"),
                ("v", "Cycle 6 visualizer modes"),
                ("K", "Cinema kinetic lyrics"),
                ("d  8  w", "Reverb / 8D / Stereo (Viz)"),
                ("f  c  u", "Tone / Karaoke / Norm (Viz)"),
                ("p  e  x", "EQ preset / toggle / reset"),
                (",", "Settings, Themes & FX"),
            ],
        ),
        (
            "Lyrics & Extras",
            &[
                ("L  S", "Toggle / re-sync lyrics"),
                ("[ ] \\", "Nudge lyric timing ∓50ms"),
                ("?", "Genius lyric explanation"),
                ("l  A", "Like song / Artist page"),
                ("I", "Listening Stats & History"),
                ("N  P  D", "Playlist / Add / Downloads"),
                ("H  F1", "Toggle this cheat sheet"),
            ],
        ),
    ];

    let build_col = |groups: [(&str, &[(&str, &str)]); 2]| -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        for (title, binds) in groups {
            lines.push(Line::from(Span::styled(format!(" {title}"), bold(t.accent))));
            for (k, d) in binds {
                lines.push(Line::from(vec![
                    Span::styled(format!("  {k:<11}"), bold(t.gold)),
                    Span::styled((*d).to_string(), fg(t.text)),
                ]));
            }
            lines.push(Line::from(""));
        }
        lines
    };

    f.render_widget(Paragraph::new(build_col(left_groups)), cols[0]);
    f.render_widget(Paragraph::new(build_col(right_groups)), cols[1]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, Terminal};

    #[test]
    fn row_hamburger_button_aligns_with_rendered_cells_and_highlights_on_hover() {
        let t = Theme::for_preset(theme::ThemePreset::default());
        let area = Rect::new(4, 2, 72, 10);
        let mut hits = HitAreas::default();
        let mut art = Art::default();

        let make_row = |i: usize, title: &str, dur: &str, file: &str, mouse: (u16, u16), h: &mut HitAreas, a: &mut Art| {
            let mut row = Row::new(&t, title.to_string());
            row.lead = (format!("{:>2}", i + 1), fg(t.faint));
            row.artist = "Artist Name".into();
            row.album = "Album Name".into();
            row.right = (dur.into(), fg(t.dim));
            row.badge = ("♥".into(), fg(t.gold));
            row.queue_next = Some(QueueNextTarget::File(file.into()));
            row.build(&t, area, second_line(area, 0, i), mouse, h, a)
        };

        let items = vec![
            make_row(0, "Short Song", "3:20", "a.opus", (0, 0), &mut hits, &mut art),
            make_row(
                1,
                "A Very Long Song Title That Needs Truncation Inside The Track Row",
                "12:04",
                "b.opus",
                (0, 0),
                &mut hits,
                &mut art,
            ),
        ];

        assert_eq!(hits.queue_next_btns.len(), 2);
        let (btn0, target0) = &hits.queue_next_btns[0];
        let (btn1, target1) = &hits.queue_next_btns[1];
        assert!(matches!(target0, QueueNextTarget::File(f) if f == "a.opus"));
        assert!(matches!(target1, QueueNextTarget::File(f) if f == "b.opus"));
        // Both hamburger buttons line up in the exact same column regardless of duration width.
        assert_eq!(btn0.x, btn1.x);
        assert_eq!(btn0.width, 3);
        assert_eq!(btn1.width, 3);
        assert_eq!(btn0.y, area.y + 1);
        assert_eq!(btn1.y, area.y + 3);

        // Render via ratatui TestBackend and verify exact cells inside each hitbox.
        let mut term = Terminal::new(TestBackend::new(80, 14)).unwrap();
        let mut state = ListState::default().with_selected(Some(0));
        term.draw(|f| {
            f.render_stateful_widget(list(&t, items, panel(&t, "All Tracks", true)), area, &mut state);
        })
        .unwrap();
        let buf = term.backend().buffer();
        for &(r, _) in &hits.queue_next_btns {
            let text: String = (r.x..r.right()).map(|x| buf[(x, r.y)].symbol()).collect();
            assert_eq!(text, " ≡ ", "hitbox {:?} did not match rendered hamburger glyph", r);
        }

        // Hovering over row 1's hamburger button highlights it with accent color + bold.
        let hover_pos = (btn1.x + 1, btn1.y);
        let mut hover_hits = HitAreas::default();
        let hovered_item = make_row(1, "Hovered Song", "3:20", "b.opus", hover_pos, &mut hover_hits, &mut art);
        let mut term2 = Terminal::new(TestBackend::new(80, 14)).unwrap();
        let mut state2 = ListState::default().with_selected(Some(0));
        term2
            .draw(|f| {
                f.render_stateful_widget(
                    list(&t, vec![ListItem::new(vec![Line::raw(""), Line::raw("")]), hovered_item], panel(&t, "All Tracks", true)),
                    area,
                    &mut state2,
                );
            })
            .unwrap();
        let cell = &term2.backend().buffer()[(btn1.x + 1, btn1.y)];
        assert_eq!(cell.symbol(), "≡");
        assert_eq!(cell.fg, t.accent);
        assert!(cell.modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn row_renders_song_plays_before_duration_and_keeps_hamburger_aligned() {
        let t = Theme::for_preset(theme::ThemePreset::default());
        let area = Rect::new(2, 1, 78, 8);
        let mut hits = HitAreas::default();
        let mut art = Art::default();

        let mut row = Row::new(&t, "Monëy so big".into());
        row.lead = (" 1".into(), fg(t.faint));
        row.artist = "Yeat".into();
        row.album = "Up 2 Më".into();
        row.plays = ("529,086,345".into(), fg(t.dim));
        row.right = ("2:40".into(), fg(t.dim));
        row.queue_next = Some(QueueNextTarget::File("money.webm".into()));
        let item = row.build(&t, area, second_line(area, 0, 0), (0, 0), &mut hits, &mut art);

        let mut term = Terminal::new(TestBackend::new(84, 10)).unwrap();
        let mut state = ListState::default().with_selected(Some(0));
        term.draw(|f| {
            f.render_stateful_widget(list(&t, vec![item], panel(&t, "All Tracks", true)), area, &mut state);
        })
        .unwrap();
        let buf = term.backend().buffer();
        let line0: String = (area.x..area.right()).map(|x| buf[(x, area.y + 1)].symbol()).collect();
        assert!(line0.contains("529,086,345  2:40"), "expected plays before duration in row: {line0}");
        let &(btn, _) = &hits.queue_next_btns[0];
        let btn_text: String = (btn.x..btn.right()).map(|x| buf[(x, btn.y)].symbol()).collect();
        assert_eq!(btn_text, " ≡ ", "hamburger hitbox misaligned when plays are shown");
    }
}
