//! Settings: storage, lyrics & audio options, scrobbling, Spotify links, and Appearance
//! (accent colour, visualizer style, Cinema and motion).

use gpui::{div, hsla, img, prelude::*, px, Context, Div, MouseButton, ObjectFit, SharedString, Window};

use super::{style::*, Player};
use crate::{ButtonAction, SettingsTab};

fn row_switch(id: &'static str, title: &'static str, detail: Option<String>, on: bool) -> gpui::Stateful<Div> {
    group_row(title, detail).id(id).cursor_pointer().hover(|s| s.bg(hover())).child(switch(on))
}

fn section(label: &'static str, card: Div) -> Div {
    div().flex().flex_col().child(section_label(label)).child(card)
}

impl Player {
    pub(super) fn render_settings(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.eng.settings_tab;
        let seg = segmented()
            .child(segment("set-gen", "General", tab == SettingsTab::General).on_click(cx.listener(|this, _, _, cx| {
                this.list.reset();
                this.act(ButtonAction::SettingsTab(SettingsTab::General), cx)
            })))
            .child(segment("set-fx", "Appearance", tab == SettingsTab::Effects).on_click(cx.listener(|this, _, _, cx| {
                this.list.reset();
                this.act(ButtonAction::SettingsTab(SettingsTab::Effects), cx)
            })));
        let header = div().flex().flex_wrap().gap(px(12.)).items_end().justify_between().child(page_title("Settings")).child(seg);
        let body = match tab {
            SettingsTab::General => self.settings_general(cx),
            SettingsTab::Effects => self.settings_effects(cx),
        };
        let page = div()
            .flex()
            .flex_col()
            .px(px(32.))
            .pt(px(32.))
            .pb(px(48.))
            .child(div().max_w(px(860.)).w_full().mx_auto().flex().flex_col().child(header).child(body));
        self.scroll_page("settings", page, cx)
    }

    fn settings_general(&mut self, cx: &mut Context<Self>) -> Div {
        let used = crate::cache::playback_cache_bytes(&self.eng.lib) + crate::stream::usage();
        let max = self.eng.max_bytes.max(1);
        let ratio = (used as f64 / max as f64).clamp(0., 1.) as f32;
        let liked = self.eng.lib.entries.values().filter(|e| e.liked).count();
        let dir = self.eng.dir.display().to_string();
        let dir_open = self.eng.dir.clone();

        let storage = group_card()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .p(px(14.))
                    .border_b_1()
                    .border_color(separator())
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .child(div().min_w_0().truncate().text_size(px(13.)).child(SharedString::from(format!(
                                "Playback cache · {} of {}",
                                crate::cache::fmt_mb(used),
                                crate::cache::fmt_mb(self.eng.max_bytes)
                            ))))
                            .child(div().flex_none().pl(px(10.)).text_size(px(12.)).text_color(text2()).child(format!("{} songs · {liked} loved", self.eng.lib.entries.len()))),
                    )
                    .child(
                        div()
                            .h(px(8.))
                            .rounded_full()
                            .bg(hsla(0., 0., 1., 0.08))
                            .child(div().h_full().w(gpui::relative(ratio.max(0.01))).rounded_full().bg(if ratio > 0.92 { danger() } else { accent_h() })),
                    )
                    .child(div().text_size(px(11.)).text_color(text3()).child(SharedString::from("Streamed audio shares this limit. Download songs to keep them offline."))),
            )
            .child(
                group_row("Cache limit", Some("Least recently used audio is removed first".into()))
                    .child(icon_button("cache-dec", "minus", 12., text()).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::CacheDec, cx))))
                    .child(div().w(px(76.)).text_center().text_size(px(13.)).font_weight(gpui::FontWeight::SEMIBOLD).child(crate::cache::fmt_mb(self.eng.max_bytes)))
                    .child(icon_button("cache-inc", "plus", 12., text()).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::CacheInc, cx)))),
            )
            .child(
                group_row("Music folder", Some(dir))
                    .child(soft_button("open-dir", Some("external"), "Show").on_click(move |_, _, _| {
                        crate::spotify::open_url_in_browser(&dir_open.to_string_lossy());
                    }))
                    .child(soft_button("prune", Some("broom"), "Prune Now").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::PruneCache, cx))))
                    .child(soft_button("import", Some("inbox"), "Import…").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::Import, cx)))),
            );

        let lib = &self.eng.lib;
        let (sync_ok, s51_ok, s51_on, s51_gpu) = settings_env_probe();
        let audio = group_card()
            .child(
                group_row(
                    "Word-level lyric sync",
                    Some(if sync_ok { "On: Whisper aligns every word to the vocals".into() } else { "Off: needs a one-time Whisper setup".into() }),
                )
                .when(sync_ok, |d| d.child(icon("check").size(px(15.)).text_color(accent_h())))
                .when(!sync_ok, |d| d.child(soft_button("setup-sync", Some("download"), "Set Up").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::SetupWhisperSync, cx))))),
            )
            .child(
                row_switch("censor", "Clean lyrics", Some("Stars out explicit words and mutes them during playback".into()), lib.censor)
                    .on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleCensor, cx))),
            )
            .when(lib.censor, |d| {
                d.child(
                    group_row("Censor sound", None).child(chip("censor-style", lib.censor_style.label(), true).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::CensorStyle, cx)))),
                )
            })
            .child(
                group_row(
                    "AI Surround",
                    Some(if let Some(gpu) = s51_gpu {
                        format!("Running on the CPU (slow): your {} GPU isn't being used", gpu.vendor()).into()
                    } else if let (true, Some(gpu)) = (s51_ok, s51_on) {
                        format!("Upmixes to your output: {} ({})", crate::surround::target_layout().label(), gpu.label()).into()
                    } else if s51_ok {
                        format!("Upmixes to your output: {}", crate::surround::target_layout().label()).into()
                    } else {
                        "Needs a one-time model download".into()
                    }),
                )
                .when(!s51_ok, |d| d.child(soft_button("setup-51", Some("download"), "Set Up").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::SetupSurround51, cx)))))
                .when(s51_gpu.is_some(), |d| d.child(soft_button("gpu-51", Some("zap"), "Use GPU").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::SetupSurround51, cx)))))
                .child(div().id("s51-sw").cursor_pointer().child(switch(lib.surround_51)).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleSurround51, cx)))),
            );

        let transitions = crate::xfade::SUPPORTED.then(|| self.settings_transitions(cx));

        // Scrobbling
        let sc = &self.eng.scrobble;
        let mut scrob = group_card();
        {
            let l = &sc.lastfm;
            let mut r = group_row(
                "Last.fm",
                Some(if l.is_connected() { format!("{} · {} scrobbled", l.username, crate::stats::fmt_commas(l.scrobbled_count)) } else { "Not connected".into() }),
            );
            if l.is_connected() {
                if !l.pending.is_empty() {
                    r = r.child(soft_button("lfm-retry", Some("refresh"), format!("Retry {}", l.pending.len())).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::FlushScrobbles, cx))));
                }
                r = r
                    .child(soft_button("lfm-profile", Some("external"), "Profile").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::LastFmOpenProfile, cx))))
                    .child(soft_button("lfm-logout", None, "Log Out").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::LastFmLogout, cx))))
                    .child(div().id("lfm-sw").cursor_pointer().child(switch(l.enabled)).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::LastFmToggle, cx))));
            } else {
                r = r
                    .child(soft_button("lfm-key", Some("external"), "Get API Key").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::LastFmCreateKey, cx))))
                    .child(pill_button("lfm-connect", "link", "Connect", true).h(px(28.)).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::LastFmLoginPrompt, cx))));
            }
            scrob = scrob.child(r);
        }
        {
            let l = &sc.listenbrainz;
            let mut r = group_row(
                "ListenBrainz",
                Some(if l.is_connected() { format!("{} · {} scrobbled", l.username, crate::stats::fmt_commas(l.scrobbled_count)) } else { "Not connected".into() }),
            );
            if l.is_connected() {
                if !l.pending.is_empty() {
                    r = r.child(soft_button("lb-retry", Some("refresh"), format!("Retry {}", l.pending.len())).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::FlushScrobbles, cx))));
                }
                r = r
                    .child(soft_button("lb-profile", Some("external"), "Profile").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ListenBrainzOpenProfile, cx))))
                    .child(soft_button("lb-logout", None, "Log Out").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ListenBrainzLogout, cx))))
                    .child(div().id("lb-sw").cursor_pointer().child(switch(l.enabled)).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ListenBrainzToggle, cx))));
            } else {
                r = r
                    .child(soft_button("lb-token", Some("external"), "Get Token").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ListenBrainzGetToken, cx))))
                    .child(pill_button("lb-connect", "link", "Connect", true).h(px(28.)).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ListenBrainzLoginPrompt, cx))));
            }
            scrob = scrob.child(r);
        }
        if !self.eng.last_scrobble_note.is_empty() {
            scrob = scrob.child(div().px(px(14.)).py(px(8.)).text_size(px(11.5)).text_color(text3()).child(SharedString::from(self.eng.last_scrobble_note.clone())));
        }

        div()
            .flex()
            .flex_col()
            .child(section("Devices", self.settings_devices(cx)))
            .child(section("Storage", storage))
            .child(section("Lyrics & Audio", audio))
            .children(transitions.map(|t| section("Transitions", t)))
            .child(section("Library", self.settings_library(cx)))
            .child(section("Scrobbling", scrob))
            .child(section("Spotify", self.settings_spotify(cx)))
    }

    /// Crossfade, and how gently EQ and effect changes come in.
    fn settings_transitions(&mut self, cx: &mut Context<Self>) -> Div {
        use crate::xfade::fade_label;
        let (secs, smart) = (self.eng.crossfade_secs(), self.eng.crossfade_smart());
        let stepper = |id: &'static str, value: String, act: fn(i8) -> ButtonAction, cx: &mut Context<Self>| {
            div()
                .flex()
                .items_center()
                .child(icon_button((id, 0usize), "minus", 12., text()).on_click(cx.listener(move |this, _, _, cx| this.act(act(-1), cx))))
                .child(div().w(px(76.)).text_center().text_size(px(13.)).font_weight(gpui::FontWeight::SEMIBOLD).child(SharedString::from(value)))
                .child(icon_button((id, 1usize), "plus", 12., text()).on_click(cx.listener(move |this, _, _, cx| this.act(act(1), cx))))
        };
        group_card()
            .child(
                group_row("Crossfade", Some("How long one song fades into the next (up to 12 s)".into()))
                    .child(stepper("xf", self.eng.crossfade_label(), ButtonAction::CrossfadeStep, cx)),
            )
            .when(secs > 0, |d| {
                d.child(
                    row_switch(
                        "xf-smart",
                        "Smart mix",
                        Some("Follows each song's tempo, key, intro and outro; clashing songs get a shorter fade".into()),
                        smart,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleCrossfadeSmart, cx))),
                )
            })
            .when(secs > 0 && smart, |d| {
                d.child(
                    row_switch(
                        "xf-beat",
                        "Beatmatch",
                        Some("Syncs the two songs' tempos and swaps the bass, like a DJ".into()),
                        self.eng.crossfade_beatmatch(),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleCrossfadeBeatmatch, cx))),
                )
            })
            .when(secs > 0, |d| {
                d.child(
                    row_switch(
                        "xf-ai",
                        "AI transitions",
                        Some("Picks a DJ-style transition for each song pair".into()),
                        self.eng.ai_transitions_on(),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleAiTransitions, cx))),
                )
            })
            .child(
                group_row("Equalizer changes", Some("How long the equalizer glides to new settings".into()))
                    .child(stepper("eq-fade", fade_label(self.eng.eq_fade_ms()), ButtonAction::EqFadeStep, cx)),
            )
            .child(
                group_row("Effect changes", Some("How long effects, vibes and speed changes blend in".into()))
                    .child(stepper("fx-fade", fade_label(self.eng.fx_fade_ms()), ButtonAction::FxFadeStep, cx)),
            )
    }

    fn settings_library(&mut self, cx: &mut Context<Self>) -> Div {
        let ui = self.eng.lib.ui.clone();
        let lfm = settings_lfm_configured();
        let off = ui.lyrics_offset_ms;
        let nudge = |id: &'static str, label: &'static str, d: i32| {
            soft_button(id, None, label).h(px(26.)).on_click(cx.listener(move |this, _, _, cx| {
                this.eng.edit(|lib| lib.ui.lyrics_offset_ms = if d == 0 { 0 } else { (lib.ui.lyrics_offset_ms + d).clamp(-3000, 3000) });
                cx.notify();
            }))
        };
        let offset = group_row(
            "Lyrics timing (all songs)",
            Some(format!(
                "{} — for Bluetooth headphones or speaker delay. Per-song nudges ([ and ]) stack on top.",
                if off == 0 { "In sync".to_string() } else if off > 0 { format!("Lyrics {off} ms later") } else { format!("Lyrics {} ms earlier", -off) }
            )),
        )
        .child(div().flex().flex_none().gap(px(6.)).child(nudge("loff-m", "−50 ms", -50)).child(nudge("loff-0", "Reset", 0)).child(nudge("loff-p", "+50 ms", 50)));
        let counts = row_switch(
            "listens",
            "Worldwide listen counts",
            Some(if lfm {
                "Play counts from Last.fm on songs and albums".into()
            } else {
                "Shows Deezer popularity. Connect Last.fm (Scrobbling, below) for real play counts".into()
            }),
            !ui.hide_listen_counts,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.eng.edit(|lib| lib.ui.hide_listen_counts = !lib.ui.hide_listen_counts);
            cx.notify();
        }));
        let n_hidden = ui.hidden.len();
        let hidden = group_row(
            "Hidden from shuffle",
            Some(if n_hidden == 0 { "Right-click a song → Hide from Shuffle to keep it out of shuffle and autoplay".into() } else { format!("{n_hidden} songs never play on their own") }),
        )
        .when(n_hidden > 0, |d| {
            d.child(soft_button("unhide", None, "Show all").h(px(26.)).on_click(cx.listener(|this, _, _, cx| {
                this.eng.edit(|lib| lib.ui.hidden.clear());
                let cur = this.eng.player.current_file.clone();
                this.eng.rebuild_upcoming(cur.as_deref());
                cx.notify();
            })))
        });
        group_card().child(offset).child(counts).child(hidden)
    }

    fn settings_spotify(&mut self, cx: &mut Context<Self>) -> Div {
        let sp = &self.eng.spotify;
        let mut account = group_row(
            "Spotify account",
            Some(if sp.is_logged_in() { format!("Logged in as {}", sp.display_name) } else { "Optional: public links work without logging in".into() }),
        );
        if sp.is_logged_in() {
            account = account
                .child(soft_button("sp-refresh", Some("refresh"), "Refresh").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::SpotifyRefresh, cx))))
                .child(soft_button("sp-logout", None, "Log Out").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::SpotifyLogout, cx))));
        } else {
            account = account
                .child(soft_button("sp-dash", Some("external"), "Dashboard").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::SpotifyDashboard, cx))))
                .child(soft_button("sp-login", None, "Log In").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::SpotifyLoginPrompt, cx))));
        }
        let mut card = group_card().child(account).child(
            group_row("Linked playlists & albums", Some(format!("{} linked", self.eng.spotify_cols.len())))
                .child(pill_button("sp-link", "plus", "Link URL or CSV", true).h(px(28.)).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::SpotifyAddUrl, cx)))),
        );

        if let Some(col) = self.eng.spotify_open_col.clone() {
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(14.))
                    .py(px(10.))
                    .border_b_1()
                    .border_color(separator())
                    .child(icon_button("sp-back", "chevron-left", 13., text()).on_click(cx.listener(|this, _, _, cx| {
                        this.eng.spotify_open_col = None;
                        this.eng.spotify_tracks.clear();
                        cx.notify();
                    })))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().text_size(px(14.)).font_weight(gpui::FontWeight::BOLD).child(SharedString::from(col.name.clone())))
                            .child(div().text_size(px(11.5)).text_color(text2()).child(format!("{} songs", self.eng.spotify_tracks.len()))),
                    )
                    .child(pill_button("sp-import", "download", "Download All", false).h(px(28.)).on_click(cx.listener(|this, _, _, cx| {
                        this.eng.start_spotify_import_all();
                        cx.notify();
                    }))),
            );
            for (i, tr) in self.eng.spotify_tracks.iter().enumerate() {
                let saved = self.eng.is_saved(&tr.title, &tr.artist, tr.duration_sec);
                let right_job = crate::Job::from_spec(tr, None);
                card = card.child(
                    div()
                        .id(("sp-tr", i))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .h(px(40.))
                        .px(px(14.))
                        .cursor_pointer()
                        .hover(|s| s.bg(hover()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.eng.start_spotify_download_track(i, true);
                            cx.notify();
                        }))
                        .on_mouse_down(MouseButton::Right, self.remote_click(right_job, cx))
                        .child(div().w(px(24.)).text_size(px(11.5)).text_color(text3()).child(format!("{}", i + 1)))
                        .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).child(SharedString::from(tr.title.clone())))
                        .child(div().w(gpui::relative(0.3)).truncate().text_size(px(12.)).text_color(text2()).child(SharedString::from(tr.artist.clone())))
                        .child(div().w(px(24.)).when(saved, |d| d.child(icon("check").size(px(13.)).text_color(accent_h()))))
                        .child(div().w(px(40.)).text_size(px(12.)).text_color(text2()).child(fmt_time(tr.duration_sec as f64))),
                );
            }
        } else {
            for (i, c) in self.eng.spotify_cols.iter().enumerate() {
                let thumb = c.cover_url.as_ref().and_then(|u| self.eng.thumbs.get(&format!("url:{u}")).cloned());
                let group = SharedString::from(format!("spc{i}"));
                card = card.child(
                    div()
                        .id(("sp-col", i))
                        .group(group.clone())
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .h(px(54.))
                        .px(px(14.))
                        .border_b_1()
                        .border_color(separator())
                        .cursor_pointer()
                        .hover(|s| s.bg(hover()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.eng.start_spotify_open_collection(i);
                            cx.notify();
                        }))
                        .child(match thumb {
                            Some(p) => img(p).size(px(38.)).rounded(px(5.)).object_fit(ObjectFit::Cover).into_any_element(),
                            None => art_placeholder_icon(38., 5., "playlist").into_any_element(),
                        })
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .child(div().truncate().text_size(px(13.)).font_weight(gpui::FontWeight::MEDIUM).child(SharedString::from(c.name.clone())))
                                .child(div().truncate().text_size(px(11.5)).text_color(text2()).child(SharedString::from(format!("{} songs · {}", c.track_count, c.subtitle)))),
                        )
                        .child(
                            div()
                                .id(("sp-unlink", i))
                                .rounded_full()
                                .p(px(5.))
                                .opacity(0.)
                                .group_hover(group, |s| s.opacity(1.))
                                .hover(|s| s.bg(danger().opacity(0.18)))
                                .child(icon("link-off").size(px(13.)).text_color(danger()))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.eng.unlink_spotify_collection(i);
                                    cx.notify();
                                })),
                        )
                        .child(icon("chevron-right").size(px(13.)).text_color(text3())),
                );
            }
            if self.eng.spotify_cols.is_empty() {
                card = card.child(
                    div()
                        .px(px(14.))
                        .py(px(12.))
                        .text_size(px(12.))
                        .text_color(text3())
                        .child(SharedString::from(format!("Nothing linked yet. Spotify login redirect URI: {}", crate::SPOTIFY_REDIRECT_URI))),
                );
            }
        }
        card
    }

    fn settings_effects(&mut self, cx: &mut Context<Self>) -> Div {
        use crate::{effects::EffectId, theme::ThemePreset, visualizer::VizMode};
        let lib = &self.eng.lib;
        let fx = lib.effects;
        let current = if fx.mono_studio {
            AccentPick::Mono
        } else if fx.album_tint {
            AccentPick::Cover
        } else {
            AccentPick::Preset(lib.theme_preset)
        };

        // Column counts divide the tile counts (12 accents, 6 visualizers) so every row is full.
        let width = (self.page_w.get() - 64.).clamp(1., 860.);
        let mut accents = tile_grid(match width {
            w if w >= 660. => 4,
            w if w >= 480. => 3,
            w if w >= 300. => 2,
            _ => 1,
        });
        let picks = ThemePreset::ALL.into_iter().map(AccentPick::Preset).chain([AccentPick::Cover, AccentPick::Mono]);
        for (i, pick) in picks.enumerate() {
            let tint = pick.swatch(self.eng.cover_accent);
            accents = accents.child(
                option_tile(("accent", i), pick.icon(), tint, pick.label(), None, pick == current)
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_accent(pick, cx))),
            );
        }

        let mut viz = tile_grid(match width {
            w if w >= 640. => 3,
            w if w >= 400. => 2,
            _ => 1,
        });
        for (i, m) in VizMode::ALL.into_iter().enumerate() {
            viz = viz.child(
                option_tile(("vizm", i), viz_icon(m), accent_h(), m.label(), Some(viz_caption(m)), m == lib.viz_mode)
                    .on_click(cx.listener(move |this, _, _, cx| this.act(ButtonAction::VizMode(m), cx))),
            );
        }
        let rainbow = group_card().mt(px(10.)).child(
            row_switch("viz-rainbow", "Rainbow colours", Some("Paint the visualizer across the colour wheel instead of your accent colour".into()), fx.rainbow_spectrum)
                .on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleEffect(EffectId::RainbowSpectrum), cx))),
        );

        let cinema = group_card().child(
            row_switch("cine-hud", "Keep controls on screen", Some("When off, Cinema's controls hide until you move the pointer".into()), self.eng.lib.ui.cine_hud)
                .on_click(cx.listener(|this, _, _, cx| this.toggle_cine_hud(cx))),
        );

        let ui = &lib.ui;
        let motion = group_card()
            .child(
                row_switch("reduced", "Reduce motion", Some("Swaps slides, bounces and Cinema shake for simple fades".into()), ui.reduced_motion)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.eng.edit(|lib| lib.ui.reduced_motion = !lib.ui.reduced_motion);
                        this.apply_theme();
                        cx.notify();
                    })),
            )
            .child(
                row_switch("static-bg", "Still artwork background", Some("Stops the cover's colours behind the Full Player from moving".into()), ui.static_backdrop)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.eng.edit(|lib| lib.ui.static_backdrop = !lib.ui.static_backdrop);
                        cx.notify();
                    })),
            );

        let notify = group_card().child(
            row_switch(
                "notify-song",
                "Song change notifications",
                Some("Shows a desktop notification with the cover when a new song starts".into()),
                ui.notify_song,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.eng.edit(|lib| lib.ui.notify_song = !lib.ui.notify_song);
                cx.notify();
            })),
        );

        div()
            .flex()
            .flex_col()
            .child(described("Accent colour", "Colours buttons, switches, the progress bar and the visualizer", accents))
            .child(described("Visualizer", "The animation on the EQ & Visualizer page", div().flex().flex_col().child(viz).child(rainbow)))
            .child(section("Cinema", cinema))
            .child(section("Motion", motion))
            .when(cfg!(target_os = "linux"), |d| d.child(section("Notifications", notify)))
    }

    /// Theme presets, album-art colour and Monochrome are one choice: picking one turns the others off.
    fn pick_accent(&mut self, pick: AccentPick, cx: &mut Context<Self>) {
        use crate::effects::EffectId;
        let fx = self.eng.lib.effects;
        if fx.mono_studio != (pick == AccentPick::Mono) {
            self.eng.trigger_button(ButtonAction::ToggleEffect(EffectId::MonoStudio));
        }
        if fx.album_tint != (pick == AccentPick::Cover) {
            self.eng.trigger_button(ButtonAction::ToggleEffect(EffectId::AlbumTint));
        }
        if let AccentPick::Preset(t) = pick {
            self.eng.trigger_button(ButtonAction::ThemePreset(t));
        }
        self.eng.set_notice(format!("Accent colour: {}", pick.label()));
        self.apply_theme();
        cx.notify();
    }
}

#[derive(Clone, Copy, PartialEq)]
enum AccentPick {
    Preset(crate::theme::ThemePreset),
    Cover,
    Mono,
}

impl AccentPick {
    fn label(self) -> &'static str {
        use crate::theme::ThemePreset;
        match self {
            // The app's own red; "Auto" only means the Omarchy theme in the terminal UI.
            AccentPick::Preset(ThemePreset::Auto) => "Pear",
            AccentPick::Preset(t) => t.label(),
            AccentPick::Cover => "Album art",
            AccentPick::Mono => "Monochrome",
        }
    }

    fn icon(self) -> &'static str {
        use crate::theme::ThemePreset::*;
        match self {
            AccentPick::Preset(Auto) => "theme-pear",
            AccentPick::Preset(Midnight) => "theme-midnight",
            AccentPick::Preset(Catppuccin) => "theme-cat",
            AccentPick::Preset(TokyoNight) => "theme-city",
            AccentPick::Preset(RosePine) => "theme-rose",
            AccentPick::Preset(Cyberpunk) => "theme-chip",
            AccentPick::Preset(Forest) => "theme-tree",
            AccentPick::Preset(Sunset) => "theme-sunset",
            AccentPick::Preset(Nord) => "theme-snow",
            AccentPick::Preset(Obsidian) => "theme-gem",
            AccentPick::Cover => "theme-cover",
            AccentPick::Mono => "theme-mono",
        }
    }

    /// The accent this choice gives the app (matches `Player::apply_theme`).
    fn swatch(self, cover: Option<ratatui::style::Color>) -> gpui::Hsla {
        use crate::theme::{Theme, ThemePreset};
        let hex = match self {
            AccentPick::Mono => Some(0xd8d8dc),
            AccentPick::Cover => cover.and_then(tui_color).map(super::lift_accent),
            AccentPick::Preset(ThemePreset::Auto) => Some(0xfa2d48),
            AccentPick::Preset(t) => tui_color(Theme::for_preset(t).accent).map(super::lift_accent),
        };
        hex.map(|h| gpui::rgb(h).into()).unwrap_or_else(text2)
    }
}

fn viz_icon(m: crate::visualizer::VizMode) -> &'static str {
    use crate::visualizer::VizMode::*;
    match m {
        Bars => "viz-bars",
        Mirror => "viz-mirror",
        Wave => "viz-wave",
        Pulse => "viz-pulse",
        Waterfall => "viz-waterfall",
        Starfield => "viz-stars",
    }
}

fn viz_caption(m: crate::visualizer::VizMode) -> &'static str {
    use crate::visualizer::VizMode::*;
    match m {
        Bars => "Spectrum bars with falling peaks",
        Mirror => "Bars mirrored around the centre",
        Wave => "Layered waves that swell with the bass",
        Pulse => "Rings that pulse out from the centre",
        Waterfall => "The spectrum scrolling up over time",
        Starfield => "Stars that rush past on the beat",
    }
}

fn tile_grid(cols: u16) -> Div {
    div().grid().grid_cols(cols).gap(px(8.))
}

/// A selectable card: tinted icon badge, name, optional one-line explanation.
fn option_tile(id: impl Into<gpui::ElementId>, glyph: &'static str, tint: gpui::Hsla, label: &'static str, caption: Option<&'static str>, on: bool) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(10.))
        .p(px(10.))
        .rounded(px(10.))
        .border_1()
        .cursor_pointer()
        .when(on, |d| d.bg(accent_h().opacity(0.14)).border_color(accent_h().opacity(0.7)))
        .when(!on, |d| d.bg(card()).border_color(separator()).hover(|s| s.bg(hover())))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(34.))
                .rounded(px(8.))
                .bg(tint.opacity(0.16))
                .child(icon(glyph).size(px(19.)).text_color(tint)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().truncate().text_size(px(13.)).font_weight(gpui::FontWeight::MEDIUM).child(label))
                .when_some(caption, |d, c| d.child(div().text_size(px(11.)).text_color(text2()).child(c))),
        )
        .when(on, |d| d.child(icon("check").size(px(14.)).text_color(accent_h())))
}

/// A section heading with a short plain-language line under it.
fn described(label: &'static str, note: &'static str, body: Div) -> Div {
    div()
        .flex()
        .flex_col()
        .child(section_label(label).pb(px(2.)))
        .child(div().px(px(4.)).pb(px(10.)).text_size(px(11.5)).text_color(text3()).child(note))
        .child(body)
}

/// (sync ready, AI Surround ready, GPU it runs on, GPU it could switch to).
fn settings_env_probe() -> (bool, bool, Option<crate::surround::GpuBackend>, Option<crate::surround::GpuBackend>) {
    use std::{cell::RefCell, time::{Duration, Instant}};
    thread_local! {
        static CACHE: RefCell<Option<(Instant, (bool, bool, Option<crate::surround::GpuBackend>, Option<crate::surround::GpuBackend>))>> = const { RefCell::new(None) };
    }
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if let Some((at, v)) = *c {
            if at.elapsed() < Duration::from_secs(3) {
                return v;
            }
        }
        let sync_ok = crate::sync::available();
        let s51_ok = crate::surround::available();
        let s51_on = if s51_ok { crate::surround::active_gpu() } else { None };
        let s51_gpu = if crate::surround::gpu_upgrade_available() {
            crate::surround::machine_gpu().map(|(b, _)| b)
        } else {
            None
        };
        let v = (sync_ok, s51_ok, s51_on, s51_gpu);
        *c = Some((Instant::now(), v));
        v
    })
}

fn settings_lfm_configured() -> bool {
    use std::{cell::RefCell, time::{Duration, Instant}};
    thread_local! {
        static CACHE: RefCell<Option<(Instant, bool)>> = const { RefCell::new(None) };
    }
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if let Some((at, v)) = *c {
            if at.elapsed() < Duration::from_secs(3) {
                return v;
            }
        }
        let v = !crate::scrobble::load_config().lastfm.api_key.trim().is_empty();
        *c = Some((Instant::now(), v));
        v
    })
}
