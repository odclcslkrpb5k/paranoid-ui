# shellcheck shell=bash
# The planted bugs that tools/plants.txt names. prove-checks runs each one in a copy of the tree.
# shellcheck disable=SC2329 # prove-checks calls each function by its name

canvas=crates/base/src/canvas.rs
drives=crates/ui/src/files/drives.rs
gallery=crates/gallery/src/main.rs
host=crates/ui/src/host.rs
menu=crates/ui/src/menu.rs
program=crates/ui/src/program.rs
table=crates/ui/src/table.rs
table_input=crates/ui/src/table/input.rs
tabs=crates/ui/src/tabs.rs
selection=crates/x11/src/selection.rs
ui=crates/ui/src/ui.rs
window=crates/x11/src/display.rs

plant_unreviewed_tool() { sed -i -E 's/^(ARG PARANOID_TOOLS_REV=).*/\10000000000000000000000000000000000000000/' Dockerfile; }
plant_inexact_pin() { sed -i 's/^proptest = { version = "=/proptest = { version = "/' Cargo.toml; }
plant_uninherited_dependency() { sed -i 's/^proptest.workspace = true/proptest = "=1.12.0"/' crates/base/Cargo.toml; }
plant_forgotten_crate() { sed -i '/^paranoid-ui-base$/d' tools/panic-crates.txt; }
plant_member_without_lints() { sed -i '/^\[lints\]/,$d' crates/gallery/Cargo.toml; }
plant_hidden_character() { printf '// \342\200\256\n' >> "$gallery"; }
plant_unexplained_constant() { printf '\npub const PLANTED: i32 = 12_345;\n' >> crates/ui/src/theme.rs; }
plant_secret() { printf '// %s%s\n' AKIA ABCDEFGHIJKLMNOP >> "$gallery"; }
plant_script_not_executable() { chmod -x tools/deny; }
plant_unformatted() { sed -i 's/^use std::fmt;$/use   std::fmt;/' "$canvas"; }
plant_unsafe_block() { printf '\npub fn planted() {\n    unsafe { std::hint::unreachable_unchecked() }\n}\n' >> "$canvas"; }
plant_unwrap() { sed -i 's/^    usize::try_from(value).unwrap_or(0)$/    usize::try_from(value).unwrap()/' "$canvas"; }
plant_refused_licence() { sed -i 's/^allow = \["MIT", /allow = [/' deny.toml; }
plant_banned_crate() { sed -i 's/{ crate = "image" }/{ crate = "bitflags" }/' deny.toml; }
plant_debug_only() { printf '\n#[cfg(not(debug_assertions))]\ncompile_error!("planted: not in release");\n' >> "$canvas"; }
# Only where the tests do not look: they would find it first.
plant_new_panic() { sed -i 's/^    let below = 255_u32/    assert!(cfg!(debug_assertions) || alpha != 77);\n&/' "$canvas"; }
plant_bevel_lit_from_below() { sed -i "s/w, h.min(1)), edges.top_left/w, h.min(1)), edges.bottom_right/" "$canvas"; }
plant_clip_ignored() { sed -i 's/^        let rect = rect.intersect(self.clip);/        let rect = rect.intersect(Rect::of(self.size));/' "$canvas"; }
plant_click_anywhere() { sed -i 's/^        self.pressed.filter(over)$/        self.pressed.filter(over).or(self.pressed)/' "$ui"; }
plant_focus_not_redrawn() { sed -i '/fn move_focus(/,/^    }/s/self.redraw(raw);/self.redraw(to.unwrap_or(raw));/' "$ui"; }
plant_stale_handle_works() { sed -i 's/slot.generation = generation;/slot.generation = generation.min(slot.generation);/' crates/ui/src/tree.rs; }
plant_secret_printed() { sed -i 's/if self.secret { "(secret)" }/if self.text().is_empty() { "(secret)" }/' crates/ui/src/widget.rs; }
plant_made_up_input_believed() { sed -i 's/let made_up = event.sent_event();/let made_up = event.sent_event() \&\& event.response_type() == 0;/' "$window"; }
plant_broken_example() { sed -i 's/^    App, Button, Entry, Id, Label, Options, Program/    Absent, App, Button, Entry, Id, Label, Options, Program/' crates/ui/README.md; }
plant_theme_ignored() { sed -i 's/canvas.fill(damage, theme.face);/canvas.fill(damage, crate::theme::CLASSIC.face);/' "$ui"; }
plant_picture_never_fades() { sed -i 's/mix(a, 0, alpha));/mix(a, a, alpha));/' "$canvas"; }
plant_scrollbar_not_redrawn() { sed -i 's/self.damage = self.damage.union(bar.rect);/self.damage = self.damage.union(bar.rect.inset(9));/' "$host"; }
plant_view_let_go_early() { sed -i 's/^        if !self.down.any() {/        if !self.down.left {/' "$host"; }
plant_layout_never_told_of_look() { sed -i 's/let wanted = (\*rect, self.look);/let wanted = (*rect, 0);/' "$host"; }
plant_clicks_too_slow_count() { sed -i 's/<= click_time$/<= click_time.saturating_mul(3)/' "$ui"; }
plant_fallback_never_asked() { sed -i 's/\&\& self.faces.len() < MAX_FACES$/\&\& self.faces.len() > MAX_FACES/' crates/text/src/font.rs; }
plant_disabled_item_chosen() { sed -i 's/is_some_and(|item| item.enabled)/is_some_and(|item| item.enabled || at > 2)/' "$menu"; }
plant_opening_click_chooses() { sed -i 's|^const CLICK: Duration = Duration::from_millis(300);|const CLICK: Duration = Duration::from_millis(100);|' "$menu"; }
plant_menu_not_redrawn() { sed -i 's/for at in \[self.lit, lit\]/for at in [lit, lit]/' "$menu"; }
plant_secret_copied() { sed -i 's|(!entry.secret).then_some(&entry.line)?|(!entry.secret \|\| entry.max > 0).then_some(\&entry.line)?|' crates/ui/src/clipboard.rs; }
plant_transfer_loses_a_byte() { sed -i 's/send.sent = send.sent.saturating_add(part.len());/send.sent = send.sent.saturating_add(part.len()).saturating_add(1);/' "$selection"; }
plant_stopped_owner_waited_for() { sed -i 's/|read| read.deadline <= now)/|read| read.deadline > now)/' "$selection"; }
plant_menu_takes_focus() { sed -i 's/^    mode != NotifyMode::GRAB$/    mode != NotifyMode::WHILE_GRABBED/' "$window"; }
plant_frame_never_given_back() { sed -i 's/checked_add(REST);/checked_add(REST.saturating_mul(99));/' crates/x11/src/surface.rs; }
plant_outlines_not_read() { sed -i 's/if depth < MAX_DEPTH {/if depth > MAX_DEPTH {/' crates/text/src/sparse.rs; }
plant_modal_lets_input_through() { sed -i 's/let is_over = |entry: &&Entry<M>| entry.modal && /let is_over = |entry: \&\&Entry<M>| !entry.modal \&\& /' "$program"; }
plant_follower_left_open() { sed -i 's/for follower in followers.into_iter().rev() {/for follower in followers.into_iter().rev().skip(1) {/' "$program"; }
plant_copy_lost_on_close() { sed -i '/let Some(at) = self.windows.iter().position(|entry| entry.id == id) else {/,/let entry = self.windows.remove(at);/{/^        self.collect_asks();$/d}' "$program"; }
plant_guard_ignored() { sed -i 's/self.held.count.load(Ordering::Acquire) > 0/self.held.count.load(Ordering::Acquire) > 1/' "$program"; }
plant_late_window_takes_keyboard() { sed -i 's/None => Asked::Nobody,/None => Asked::Start,/' crates/ui/src/app.rs; }
plant_handle_of_another_window() { sed -i 's/slot.node.as_mut().filter(|_| slot.generation == raw.generation)/slot.node.as_mut().filter(|_| slot.generation >= raw.generation)/' crates/ui/src/tree.rs; }
plant_wheel_loses_its_rest() { sed -i 's/axis.rest = parts - whole;/axis.rest = 0.0 * (parts - whole);/' crates/x11/src/wheel.rs; }
plant_tray_icon_names_no_size() { sed -i 's/let hints = WmSizeHints { min_size: least, /let hints = WmSizeHints { base_size: least, /' crates/x11/src/tray.rs; }
plant_menu_deaf_to_other_windows() { sed -i 's/let Some(ui) = others.find(|ui| ui.has_popup()) else {/let Some(ui) = others.find(|ui| ui.has_popup() \&\& ui.is_popup) else {/' "$program"; }
plant_clear_pixels_colour_a_small_image() { sed -i 's/let (weight, alpha) = (tall \* wide, f64::from(a));/let (weight, alpha) = (tall * wide, f64::from(a).max(1.0));/' crates/base/src/image.rs; }
plant_canvas_kept_by_the_c_library() { sed -i 's/^const ROOMY: usize = 9 << 20;/const ROOMY: usize = 1 << 18;/' "$canvas"; }
plant_canvas_never_given_back() { sed -i 's/} else if !display.in_use(frame.shown) {/} else if !display.in_use(frame.shown) \&\& size.w() == 0 {/' crates/ui/src/app.rs; }
plant_more_shown_than_drawn() { sed -i 's/let damage = damage.intersect(Rect::of(canvas.size()));/let damage = Rect::new(0, damage.y(), canvas.size().w(), damage.h());/' crates/x11/src/surface.rs; }
plant_tab_always_at_the_end() { sed -i 's/insert(at.min(tabs.tabs.len()), tab)/insert(at.max(9).min(tabs.tabs.len()), tab)/' crates/ui/src/tabs.rs; }
plant_line_breaks_before_an_accent() { sed -i 's/if letters.around(end).0 != end {/if letters.around(end).0 > end {/' crates/text/src/rich.rs; }
plant_spaces_need_room() { sed -i "s/    c == ' ' || !c.is_ascii()/    c == '\\\\t' || !c.is_ascii()/" crates/text/src/rich.rs; }
plant_clicks_fall_one_letter_late() { sed -i 's/self.letters(run).find(|(_, place)| place.contains(&x))/self.letters(run).find(|(_, place)| x < place.start)/' crates/text/src/rich.rs; }
plant_pipes_are_offered() { sed -i 's/    (is_folder || meta.is_file()).then_some/    (is_folder || !meta.is_symlink()).then_some/' crates/ui/src/files.rs; }
plant_enter_replaces_a_file() { sed -i 's/.default_button("Cancel", event(Step::Move(0)))/.default_button("Cancel", event(Step::Replace))/' crates/ui/src/files.rs; }
plant_late_folder_is_shown() { sed -i 's/Step::Read(asked, listing) if asked == self.asked =>/Step::Read(asked, listing) if asked <= self.asked =>/' crates/ui/src/files.rs; }
plant_name_hides_its_end() { sed -i 's/202e}/202d}/' crates/ui/src/files.rs; }
plant_letters_start_over() { sed -i 's/^        while self.last.1 <= at {/        self.last = (0, 0);\n&/' crates/text/src/rich.rs; }
plant_selection_ends_a_letter_early() { sed -i 's|place.end.saturating_sub(place.start) / 2)|place.end.saturating_sub(place.start) / 9)|' crates/text/src/rich.rs; }
plant_mouse_never_shows_text() { sed -i 's/if std::mem::replace(&mut surface.pointer, pointer) == pointer {/if id.0 != 0 || std::mem::replace(\&mut surface.pointer, pointer) == pointer {/' "$window"; }
plant_emoji_fall_apart() { sed -i 's/Char { c, cluster, apart: false }/Char { c, cluster, apart: true }/' crates/text/src/emoji.rs; }
plant_unseen_sign_takes_room() { sed -i "s/| '\\\\u{feff}'/| '\\\\u{fefe}'/" crates/text/src/font.rs; }
plant_emoji_font_not_found() { sed -i 's/choices.iter().find(|choice| choice.in_color)/choices.iter().find(|choice| !choice.in_color)/' crates/ui/src/fonts.rs; }
plant_dead_keys_are_dead() { sed -i 's/let begins = symbol == MULTI_KEY || DEAD.contains(&symbol);/let begins = symbol == MULTI_KEY;/' crates/x11/src/compose.rs; }
plant_short_rule_hides_a_long_one() { sed -i 's/for length in 1..keys.len() {/for length in 3..keys.len() {/' crates/x11/src/compose.rs; }
plant_greek_types_nothing() { sed -i 's/0x100..=0x20ff => keysyms()/0x1000..=0x20ff => keysyms()/' crates/base/src/keysym.rs; }
plant_photos_lie_on_their_side() { sed -i 's/6 => (y, bottom.saturating_sub(x)),/6 => (y, bottom.saturating_sub(x).max(1)),/' crates/image/src/turn.rs; }
plant_inks_are_inverted() { sed -i 's/info.adobe_transform.is_some();/info.adobe_transform.is_none();/' crates/image/src/file.rs; }
plant_gif_stands_elsewhere() { sed -i 's/row.iter_mut().skip(left).zip(from)/row.iter_mut().skip(left.max(9)).zip(from)/' crates/image/src/file.rs; }
plant_badges_without_words() { sed -i 's/        let Typeface { data, index, .. } = self.face(query)?;/        let Typeface { data, index, .. } = self.face(query).filter(|_| query.width == 0)?;/' crates/ui/src/drawings.rs; }
plant_wrong_font_stays() { sed -i 's/changed.store(true, Ordering::Release);/changed.store(false, Ordering::Release);/' crates/ui/src/app.rs; }
plant_character_always_asked() { sed -i 's/            if !recalled.is_empty() {/            if recalled.is_empty() {/' crates/ui/src/fonts.rs; }
plant_emoji_shown_is_told() { sed -i 's/let is_due = is_unknown || unchecked/let is_due = is_unknown \&\& unchecked/' crates/ui/src/fonts.rs; }
plant_answered_frame_waits() { sed -i 's/let was_told = program.has_messages();/let was_told = program.has_messages() \&\& program.has_orders();/' crates/ui/src/app.rs; }
plant_fonts_not_remembered() { sed -i 's/        if now != before {/        if now == before {/' crates/ui/src/fonts.rs; }
plant_private_leaves_a_trace() { sed -i 's/        if !self.leaves_traces {/        if !self.leaves_traces \&\& paths_are_secret() {/; s/^const RECENT: .*/&\nconst fn paths_are_secret() -> bool {\n    false\n}/' crates/ui/src/files.rs; }
plant_ends_before_it_is_remembered() { sed -i -e 's/^        work();$/        drop(alive);/;t' -e 's/^        drop(alive);$/        work();/' crates/ui/src/files.rs; }
plant_damaged_list_written() { sed -i 's/            Err(_) => return (all, None),/            Err(_) => return (all, Some(end.max(1))),/' crates/ui/src/files/records.rs; }
plant_unreadable_file_replaced() { sed -i 's/        Err(why) if why.kind() == ErrorKind::NotFound => Ok(None),/        Err(why) if why.kind() != ErrorKind::PermissionDenied => Ok(None),/' crates/ui/src/files/records.rs; }
plant_hover_after_a_scroll_is_old() { sed -i 's/^\( \{12\}\| \{16\}\)self.hover_stale = true;$/\1self.hover_stale = false;/' crates/ui/src/host.rs; }
plant_link_tip_is_nowhere() { sed -i 's/let part = part.moved(self.inside.x(), self.inside.y()).intersect/let part = part.intersect/' crates/ui/src/host.rs; }
plant_secret_left_in_sight() { sed -i 's/                    if !active {/                    if !active \&\& self.is_popup {/' "$ui"; }
plant_held_key_is_recorded() { sed -i 's/Some(held) == key \&\& self.clock <= until/Some(held) == key \&\& self.clock > until/' crates/ui/src/record.rs; }
plant_shift_is_a_hotkey() { sed -i 's/matches!(symbol, 0xffe1..=0xffee/matches!(symbol, 0xffe3..=0xffee/' crates/base/src/hotkey.rs; }
plant_kerning_of_another_pair() { sed -i 's/glyph.advance.saturating_sub(is_alone(glyph.id))/is_alone(glyph.id).saturating_sub(glyph.advance)/' crates/text/src/kern.rs; }
plant_layout_drawn_as_it_likes() { sed -i 's/let advances = self.advances.get(run.advances..).unwrap_or_default();/let advances = self.advances.get(..0).unwrap_or_default();/' crates/text/src/rich.rs; }
plant_places_listed_twice() { sed -i 's/            if !places.iter().any(is_it) {/            if places.is_empty() || !places.iter().all(is_it) {/' crates/ui/src/files/records.rs; }
plant_path_forgets_the_way_back() { sed -i 's/        if !self.deep.starts_with(folder) {/        if self.deep != *folder {/' crates/ui/src/files.rs; }
plant_telltale_stays() { sed -i 's/    if read.is_ok() \&\& start == HEAD_OF_TELLTALE {/    if read.is_err() \&\& start == HEAD_OF_TELLTALE {/' crates/ui/src/remembered.rs; }
plant_path_drops_on_what_it_may_not() { sed -i 's/        self.drop_on = at.filter(|_| verdict != Verdict::No);/        self.drop_on = at.filter(|_| over.is_some());/' crates/ui/src/path_bar.rs; }
plant_view_height_ignored() { sed -i 's/self.min.h().max(height)/self.min.h().min(height)/' crates/ui/src/host.rs; }
plant_shuttle_jumps_when_taken() { sed -i 's/        let held = if before.contains(at) {/        let held = if before.contains(at) \&\& self.steps.is_some() {/' crates/ui/src/shuttle.rs; }
plant_shuttle_torn_from_the_hand() { sed -i 's/        self.held.map_or(self.position, |held| held.position)/        self.held.map_or(self.position, |held| held.position.max(self.position))/' crates/ui/src/shuttle.rs; }
plant_still_from_far_away() { sed -i 's/        let near = self.end.checked_div(count).unwrap_or(0);/        let near = self.end.checked_div(count.min(2)).unwrap_or(0);/' crates/ui/src/shuttle.rs; }
plant_list_forgets_what_was_held() { sed -i 's/                    Some((_, held)) => self.activate(response, held),/                    Some(_) => self.activate(response, Modifiers::default()),/' crates/ui/src/list.rs; }
plant_click_ends_on_another_row() { sed -i 's/        self.text == other.text \&\& self.detail == other.detail \&\& is_same_picture/        self.text == other.text || self.detail != other.detail || is_same_picture/' crates/ui/src/list.rs; }
plant_pointer_hides_while_it_is_held() { sed -i 's/        let is_needed = self.is_held() || self.has_popup();/        let is_needed = self.is_held() \&\& self.has_popup();/' crates/ui/src/rest.rs; }
plant_fullscreen_is_believed_before_it_is_so() { sed -i 's/        self.wants_fullscreen = Some(fullscreen);/        self.is_fullscreen = fullscreen;\n        self.wants_fullscreen = Some(fullscreen);/' crates/ui/src/ui.rs; }
plant_hidden_pointer_is_a_dot() { sed -i 's/CreateGCAux::new().foreground(0)/CreateGCAux::new().foreground(1)/' crates/x11/src/display.rs; }
plant_raise_forgets_the_user() { sed -i 's/            self.orders.push(Order::Raise(front, self.now));/            self.orders.push(Order::Raise(front, None));/' crates/ui/src/program.rs; }
plant_cut_text_leaves_no_room_for_its_sign() { sed -i 's/            if width.saturating_add(beside).saturating_add(sign_width) <= room {/            if width.saturating_add(beside).saturating_add(sign_width) > beside {/' crates/text/src/fit.rs; }
plant_click_on_rows_not_drawn_yet() { sed -i 's/        self.seen = Some(self.seen.map_or(same, |seen| seen.min(same)));/        self.seen = Some(self.seen.map_or(rows.len(), |seen| seen.min(same)));/' crates/ui/src/list.rs; }
plant_repeat_is_a_new_press() { sed -i 's/                let is_repeat = self.key_up.take() == Some((e.detail, e.time));/                let is_repeat = self.key_up.take() == Some((e.detail, 0));/' crates/x11/src/display.rs; }
plant_held_key_answers_again() { sed -i 's/        if self.is_repeat \&\& self.is_once(key, held) {/        if self.is_repeat \&\& !self.is_once(key, held) {/' crates/ui/src/ui.rs; }
plant_unknown_modifier_left_out() { sed -i 's/        const ALL: u16 = 0xff;/        const ALL: u16 = 0x5f;/' crates/x11/src/keys.rs; }
plant_revealed_by_the_old_heights() { sed -i 's/        self.is_to_reveal = self.seen.is_some();/        self.is_to_reveal = self.seen.is_none();/' crates/ui/src/list.rs; }
plant_film_drawn_over_controls() { sed -i 's/        let (seen, _) = self.room.parts(picture.size);/        let seen = vec![self.room.place(picture.size)];/' crates/x11/src/film.rs; }
plant_buffer_free_while_it_is_shown() { sed -i 's/^            self.shown.map(|picture| picture.buffer),$/            None,/' crates/x11/src/film.rs; }
plant_file_may_shrink() { sed -i 's/SealFlags::SHRINK | SealFlags::SEAL)/SealFlags::SEAL)/' crates/x11/src/film.rs; }
plant_picture_past_the_end_of_its_file() { sed -i 's/meta.len() >= length)/meta.len() != length)/' crates/x11/src/film.rs; }
plant_picture_too_soon() { sed -i 's/number.saturating_add(count))/number.saturating_add(count \/ 4))/' crates/x11/src/film.rs; }
plant_room_told_again_and_again() { sed -i 's/std::mem::replace(\&mut surface.told, size) != size/std::mem::replace(\&mut surface.told, size) == size/' crates/ui/src/surface.rs; }
plant_panel_covers_what_should_fit() { sed -i 's/        let room = self.room_at(self.pointer_place()?)?;/        let room = self.monitor(Rect::default())?;/' crates/x11/src/display.rs; }
plant_controls_take_the_keyboard() { sed -i 's/if self.focus != to \&\& !to.is_some_and(|raw| self.tree.has_no_keyboard(raw)) {/if self.focus != to \&\& to.is_none_or(|raw| self.tree.usable(raw)) {/' "$ui"; }
plant_anybody_asks_for_passwords() { sed -i 's/Rule::new().sender(SERVICE).interface(INTERFACE)/Rule::new().interface(INTERFACE)/' "$drives"; }
plant_password_has_no_end() { sed -i 's/^        secret.push(0);$/        secret.extend(None::<u8>);/' "$drives"; }
plant_locked_drive_waits_for_ever() { sed -i 's/if self.mounts.asking.take_if(|asking| asking.mounting == mounting).is_some() {/if self.mounts.asking.take_if(|asking| asking.mounting != mounting).is_some() {/' crates/ui/src/files/mounting.rs; }
plant_mounted_drive_takes_the_user_along() { sed -i 's/let is_wanted = done.asked == self.asked;/let is_wanted = done.asked <= self.asked;/' crates/ui/src/files/mounting.rs; }
plant_drive_twice_among_places() { sed -i 's/                if all.iter().any(is_it) {/                if all.iter().all(is_it) {/' crates/ui/src/files/mounting.rs; }
plant_only_inside_the_pointer_rests() { sed -i 's/let due = Some(self.clock.saturating_add(after));/let due = self.pointer_inside.then(|| self.clock.saturating_add(after));/' crates/ui/src/rest.rs; }
plant_shape_in_another_colour() { sed -i 's/map(|&\[.., a\]| \[r, g, b, a\])/map(|\&[.., a]| [b, g, r, a])/' crates/x11/src/tray.rs; }
plant_panel_changes_colour_unheard() { sed -i 's/        if ink != self.ink {/        if ink.is_some() \&\& self.ink.is_none() {/' crates/x11/src/tray.rs; }
plant_icon_drawn_over_the_last() { sed -i 's/connection.clear_area(false, window, 0, 0, 0, 0)/connection.clear_area(false, window, 0, 0, 1, 1)/' crates/x11/src/tray.rs; }
plant_second_bar_takes_no_room() { sed -i 's/if is_below { thickness }/if is_below \&\& !is_beside { thickness }/' "$host"; }
plant_wheel_to_the_side_goes_down() { sed -i 's/let is_aside = aside \&\& /let is_aside = !aside \&\& /' "$ui"; }
plant_table_asks_for_every_cell() { sed -i 's/        for place in first..end.min(window.end) {/        for place in first..end.max(window.end) {/' crates/ui/src/table/paint.rs; }
plant_sorting_selects_another() { sed -i 's/(self.selected, self.chosen) = (new, chosen);/(self.selected, self.chosen) = (new.min(self.selected), chosen);/' "$table"; }
plant_click_on_what_came_since() { sed -i 's/            saw.is_some() \&\& saw == self.key_at(place)/            saw.is_some()/' "$table"; }
plant_double_click_opens_another() { sed -i 's/            (Some(old), Some(new)) => old == new,/            (Some(old), Some(new)) => old == new || place > 0,/' "$table_input"; }
plant_border_dragged_untold() { sed -i 's/if self.columns.width(column) == Some(width) {/if self.columns.width(column).is_some() || width == 0 {/' "$table_input"; }
plant_heading_left_pressed() { sed -i 's/                let is_on = self.is_on_heading(column, at);/                let is_on = self.is_on_heading(column, at) || from >= 0;/' "$table_input"; }
plant_volume_goes_the_wrong_way() { sed -i 's/i64::from(all \/ NOTCH).saturating_neg();/i64::from(all \/ NOTCH);/' crates/ui/src/shuttle.rs; }
plant_volume_as_long_as_the_window() { sed -i 's/            let more = match node.most.filter(|_| across) {/            let more = match node.most.filter(|_| !across) {/' crates/ui/src/layout.rs; }
plant_icon_ignores_the_button() { sed -i 's/Point::new(left, top), size.h(), ink),/Point::new(left, top), size.h(), theme.text),/' crates/ui/src/paint.rs; }
plant_numbers_sorted_as_letters() { sed -i 's/            bytes.extend(u32::try_from(digits.len()).unwrap_or(u32::MAX).to_be_bytes());/            bytes.extend(0_u32.to_be_bytes());/' crates/ui/src/table/order.rs; }
plant_nothing_comes_first() { sed -i 's/        (a, b) => a.is_none().cmp(&b.is_none()),/        (a, b) => b.is_none().cmp(\&a.is_none()),/' crates/ui/src/table/order.rs; }
plant_place_told_for_a_row() { sed -i 's/            Some(order) => order.row(place),/            Some(order) => order.row(place).map(|_| place),/' "$table"; }
plant_unseen_page_selected() { sed -i 's/        \*picked = Picked::of(window);/        *picked = Picked::of(0..window.end);/' "$table_input"; }
plant_unseen_row_opened() { sed -i 's/let is_here = window.contains(&self.selected);/let is_here = window.end > self.selected;/' "$table_input"; }
plant_pager_loses_the_keyboard() { sed -i 's/            if !on \&\& ui.has_focus(button) {/            if on \&\& ui.has_focus(button) {/' crates/ui/src/table/pager.rs; }
plant_whole_text_never_told() { sed -i 's/        let is_cut = text.width(cell.style(), &cell.text) > room;/        let is_cut = text.width(cell.style(), \&cell.text) < room;/' "$table"; }
plant_headings_out_of_reach() { sed -i 's/if cx.is_repeat { Response::none() } else { self.go_to_heading(0) }/if cx.is_repeat { self.go_to_heading(0) } else { Response::none() }/' "$table_input"; }
plant_bar_goes_over_the_panes() { sed -i 's/    let (kept, thick) = (split.size.clamp(least, most), thickness(theme));/    let (kept, thick) = (split.size.clamp(least.min(9), most), thickness(theme));/' crates/ui/src/split.rs; }
plant_bar_stays_when_a_pane_goes() { sed -i 's/        let is_between = is_there(first) \&\& is_there(second);/        let is_between = is_there(first) || is_there(second);/' crates/ui/src/split.rs; }
plant_bar_stays_where_it_was_not_meant() { sed -i 's/            self.release_bar(raw, false);/            self.release_bar(raw, true);/' "$ui"; }
plant_late_choices_are_shown() { sed -i '/pub(crate) fn supply/,/^    }/s/if query.number != self.last || self.state/if query.number > self.last || self.state/' crates/ui/src/choices.rs; }
plant_secret_is_searched_for() { sed -i 's/filter(|_| !self.secret \&\& self.number.is_none())/filter(|_| self.number.is_none())/' crates/ui/src/choices/suggest.rs; }
plant_search_loses_the_keyboard() { sed -i 's/filter(|search| self.ui.focus != Some(search.raw))/filter(|_| self.ui.focus.is_none())/' crates/ui/src/choices/popup.rs; }
plant_chip_goes_when_let_go_elsewhere() { sed -i 's/Some((cross, _)) if self.cross_at(at) == Some(cross) =>/Some((cross, _)) if self.cross_at(at) != Some(usize::MAX) =>/' crates/ui/src/choices/dropdown.rs; }
plant_list_outlives_its_control() { sed -i 's/is_some_and(|open| !self.tree.usable(open.owner()))/is_some_and(|open| self.tree.get(open.owner()).is_none())/' "$ui"; }
plant_chips_grow_under_the_list() { sed -i '/fn place_chips/,/^    }/s/        if !self.is_open {/        if self.line > 0 {/' crates/ui/src/choices/dropdown.rs; }
plant_closed_branch_keeps_the_keyboard() { sed -i 's/contains(\&self.table.selected)/contains(\&self.table.page)/' crates/ui/src/table/tree.rs; }
plant_row_is_below_twice() { sed -i 's/Some(id) if self.above(id) == above \&\& here.insert(id) =>/Some(id) if self.above(id) == above =>/' crates/ui/src/table/nodes.rs; }
plant_branch_is_asked_for_twice() { sed -i 's/matches!(entry.below, Below::Unknown | Below::Failed(_))/matches!(entry.below, Below::Unknown | Below::Waiting | Below::Failed(_))/' crates/ui/src/table/nodes.rs; }
plant_sign_counts_unseen() { sed -i 's/filter(|_| self.table.is_as_seen(place))/filter(|_| place < 9)/' crates/ui/src/table/tree.rs; }
plant_subtitles_lie_under_the_controls() { sed -i 's/unwrap_or(film.bottom()).max(film.y()).min(film.bottom())/unwrap_or(0).max(film.bottom())/' crates/ui/src/subtitles.rs; }
plant_letters_have_no_outline() { sed -i 's/let behind = share(edge, 0xff_u8.saturating_sub(letter));/let behind = share(edge.min(9), 0xff_u8.saturating_sub(letter));/' crates/ui/src/subtitles.rs; }
plant_letters_wait_for_another_picture() { sed -i 's/Some(part) if self.coming.is_none() => self.draw/Some(part) if self.coming.is_none() \&\& part.is_empty() => self.draw/' crates/x11/src/film.rs; }
plant_old_letters_stay() { sed -i 's/let gone = old.iter().filter(|letters| !new.contains(letters));/let gone = new.iter().filter(|letters| !old.contains(letters));/' crates/x11/src/film.rs; }
plant_compact_is_as_high() { sed -i 's/^    if is_compact {$/    if is_compact \&\& icon.w() > 99 {/' crates/ui/src/layout.rs; }
plant_path_icon_has_no_room() { sed -i 's/width(label).saturating_add(icon.map_or(0, /width(label).max(icon.map_or(0, /' crates/ui/src/path_bar.rs; }
plant_touchpad_is_a_wheel() { sed -i 's/\[atoms.TAPPING, atoms.SYNAPTICS\]/[atoms.SYNAPTICS, atoms.SYNAPTICS]/' crates/x11/src/display.rs; }
plant_slider_turns_the_film() { sed -i 's/let is_its_own = matches!(&node.kind, Kind::View(_) | Kind::Tabs(_))/let is_its_own = matches!(\&node.kind, Kind::Tabs(_))/' crates/ui/src/surface.rs; }
plant_late_window_gets_no_keyboard() { sed -i 's/(self.last == 1 \&\& is_new(self.begun.elapsed()))/(self.last == 0 \&\& is_new(self.begun.elapsed()))/' "$program"; }
plant_chinese_letter_by_letter() { sed -i 's/            self.learn_all(text);/            self.learn_all("");/' crates/text/src/font.rs; }
plant_turn_changes_over() { sed -i 's/let before = self.turning.filter(goes_on);/let before = self.turning.filter(goes_on).filter(|_| at.x < 0);/' "$ui"; }
plant_name_turns_itself() { sed -i "s/(None, _) if !c.is_control() \&\& !is_silent(c) => c,/(None, _) if !c.is_control() => c,/" crates/text/src/line.rs; }
plant_hebrew_from_the_left() { sed -i 's/|spot| edge(spot, false)/|spot| edge(spot, spot.is_backward)/' crates/text/src/line.rs; }
plant_letters_do_not_join() { sed -i 's/if std::mem::replace(&mut self.has_rules, true)/if !std::mem::replace(\&mut self.has_rules, true)/' crates/text/src/sparse.rs; }
plant_letters_on_whole_pixels() { sed -i 's/let place = placed.x.rem_euclid(PLACES);/let place = placed.x.rem_euclid(PLACES).min(0);/' crates/text/src/line.rs; }
plant_letters_turned_around() { sed -i "s/OVERRIDES.contains(&c) => /OVERRIDES.starts_with(\&[c]) => /" crates/text/src/sides.rs; }
plant_hebrew_begins_left() { sed -i 's/Align::Start if line.is_backward => free,/Align::Start if line.is_backward => 0,/' crates/text/src/rich.rs; }
plant_space_pushes_the_line() { sed -i 's/if base % 2 == 1 { 0_i32.saturating_sub(hanging) } else { 0 }/if base % 2 == 1 { hanging.min(0) } else { 0 }/' crates/text/src/rich.rs; }
plant_cut_is_not_measured_again() { sed -i 's/let excess = self.width(&around(text, &out)).saturating_sub(room);/let excess = self.width(ELLIPSIS).saturating_sub(room);/' crates/text/src/fit.rs; }
plant_fuzzer_finds_a_fault() { sed -i 's/is_some_and(|found| found <= at)/is_some_and(|found| found < at)/' fuzz/fuzz_targets/text.rs; }
plant_menu_of_another_row() { sed -i 's/            let response = self.choose_for_menu(place);/            let response = self.choose_for_menu(self.selected);/' crates/ui/src/table/input.rs; }
plant_menu_out_of_sight() { sed -i 's/        let part = self.rect(self.selected).intersect(self.body());/        let part = self.rect(self.selected).moved(0, self.room.h());/' crates/ui/src/table/input.rs; }
plant_menu_leaves_one_of_many() { sed -i 's/self.chosen.as_ref().map_or(row == self.selected, |(rows, _)| rows.contains(&row));/self.chosen.as_ref().map_or(row == self.selected, |(rows, _)| rows.len() == row);/' crates/ui/src/list.rs; }
plant_editor_undoes_by_letters() { sed -i 's/let is_new = was_space \&\& !is_space ||/let is_new = !was_space \&\& !is_space ||/' crates/ui/src/editor/history.rs; }
plant_editor_saved_too_soon() { sed -i 's/        self.saved == self.now$/        self.saved <= self.now/' crates/ui/src/editor/history.rs; }
plant_editor_draws_too_little() { sed -i 's/let is_same = now.number == before.number;/let is_same = now.number >= before.number;/' crates/ui/src/editor/input.rs; }
plant_editor_pastes_what_is_unseen() { sed -i 's/filter(|c| !c.is_control()/filter(|c| !c.is_whitespace()/' crates/ui/src/editor/input.rs; }
plant_editor_is_written_in_though_read() { sed -i '/fn typed(/,/let before/ s/if self.is_read_only {/if self.is_read_only \&\& new.is_empty() {/' crates/ui/src/editor/input.rs; }
plant_editor_forgets_dos() { sed -i 's/if ends > 0 \&\& text.matches/if ends > 9 \&\& text.matches/' crates/ui/src/editor/shared.rs; }
plant_editor_line_end_is_the_next() { sed -i 's/saturating_add(bytes.end), is_end: !is_last }/saturating_add(bytes.end), is_end: is_last }/' crates/ui/src/editor/input.rs; }
plant_editor_piece_too_long() { sed -i 's/            \&\& text.len().saturating_add(next.text.len()) <= LONGEST/            \&\& text.len().saturating_add(next.text.len()) >= LONGEST/' crates/ui/src/editor/text.rs; }
plant_arrows_go_through_the_text() { sed -i 's/if is_right { x > here } else { x < here };/if is_right { x < here } else { x > here };/' crates/ui/src/widget.rs; }
plant_tab_leaves_the_editor() { sed -i 's/taker.filter(|_| held.types())/taker.filter(|_| held.ctrl)/' "$ui"; }
plant_find_stops_at_the_end() { sed -i 's/let edge = if is_forward { 0 } else/let edge = if is_forward { usize::MAX } else/' crates/ui/src/editor/find_bar.rs; }
plant_find_halves_a_letter() { sed -i 's/!first.is_some_and(is_joined) \&\& !after.is_some_and(is_joined)/!first.is_some_and(is_joined) \&\& !first.or(after).is_some_and(is_joined)/' crates/ui/src/editor/find.rs; }
plant_find_forgets_long_lines() { sed -i 's/if !piece.ends \&\& next.is_some() {/if !piece.ends \&\& next.is_none() {/' crates/ui/src/editor/find.rs; }
plant_find_back_twice() { sed -i 's/let is_here = range.start <= stop;/let is_here = range.start <= stop.saturating_mul(2);/' crates/ui/src/editor/find.rs; }
plant_replace_all_in_many_steps() { sed -i 's/let response = self.replace(first..last, \&all);/let response = self.replace(first..first, \&all);/' crates/ui/src/editor/find_bar.rs; }
plant_replace_all_over_the_top() { sed -i 's/if rest.saturating_add(all.len()) > self.max {/if rest.saturating_add(all.len()) > MAX_BYTES {/; s/^use super::{Editor, Find};/use super::{Editor, Find, MAX_BYTES};/' crates/ui/src/editor/find_bar.rs; }
plant_line_numbers_on_every_piece() { sed -i 's/(number, (own == 0).then_some(number));/(number, Some(number));/' crates/ui/src/editor.rs; }
plant_style_is_not_asked_again() { sed -i 's/if let Some(kept) = self.kept.get(&key).filter/if let Some(kept) = self.kept.values().next().filter/' crates/ui/src/editor.rs; }
plant_numbers_below_stay_old() { sed -i 's/\&\& now.lines == before.lines;/\&\& now.lines >= before.lines;/' crates/ui/src/editor/input.rs; }
plant_accent_apart_at_a_seam() { sed -i 's/            if !part.ends {/            if !part.ends \&\& new.is_empty() {/' crates/ui/src/editor/text.rs; }
plant_edits_forget_undo() { sed -i 's/        inner.put_in(\&step.backward());/        inner.text.replace_all(\&step.backward());/' crates/ui/src/editor/shared.rs; }
plant_edits_without_end() { sed -i 's/while self.bytes > MOST_KEPT \&\&/while self.bytes > usize::MAX - MOST_KEPT \&\&/' crates/ui/src/editor/follow.rs; }
plant_sight_echoes() { sed -i 's/        self.goes_to = Some(to);/        self.note_sight();\n        self.goes_to = Some(to);/' crates/ui/src/editor/follow.rs; }
plant_place_lost_with_the_bar() { sed -i 's/if self.goes_to.is_none() \&\& self.position > 0 {/if self.goes_to.is_none() \&\& self.position < 0 {/' crates/ui/src/editor.rs; }
plant_long_text_laid_out_twice() { sed -i 's/if bars_now == (false, false) || self/if bars_now != (true, true) || self/' crates/ui/src/host.rs; }
plant_saved_though_never_written() { sed -i 's/        self.saved = version;/        self.saved = version.max(self.now);/' crates/ui/src/editor/history.rs; }
plant_saved_for_another_text() { sed -i 's/        if version < self.first {/        if version < Version(0) {/' crates/ui/src/editor/history.rs; }
plant_style_of_another_line() { sed -i 's/let line = if self.marks.is_some() {/let line = if self.marks.is_none() {/' crates/ui/src/editor.rs; }
plant_typing_waits_for_the_screen() { sed -i 's#{ How::COPY | How::ASYNC } else { How::COPY }#{ How::COPY } else { How::COPY | How::ASYNC }#' crates/x11/src/film.rs; }
plant_outline_cut_off_below() { sed -i 's/let rim = thick.saturating_add(SOFT);/let rim = thick.saturating_add(SOFT).min(0);/' crates/ui/src/subtitles.rs; }
plant_strangers_name_widens_the_window() { sed -i 's/saturating_add(edges).min(most)$/saturating_add(edges)/' crates/ui/src/choices/dropdown.rs; }
plant_other_choices_are_cut() { sed -i '/self.source.replace(choices);/{n;s/self.widest = None;/self.lit = None;/}' crates/ui/src/choices/dropdown.rs; }
plant_later_input_overtakes_a_key() { sed -i 's/if waits \&\& is_input(&incoming)/if waits \&\& !is_input(\&incoming)/' crates/ui/src/input_method/typing.rs; }
plant_anybody_types_for_the_user() { sed -i 's/Rule::new().sender(SERVICE).interface(CONTEXT)/Rule::new().interface(CONTEXT)/' crates/ui/src/input_method.rs; }
plant_secret_goes_to_an_input_method() { sed -i 's/!self.secret \&\& self.number.is_none()/self.number.is_none()/' crates/ui/src/writing.rs; }
plant_keys_go_there_unasked() { sed -i 's/None => in_settings.is_some_and(is_known),/None => in_settings.is_none_or(is_known),/' crates/ui/src/input_method.rs; }
plant_what_is_made_is_lost() { sed -i 's/filter(|composed| composed.is_kept)/filter(|composed| !composed.is_kept)/' crates/ui/src/writing.rs; }
plant_old_words_go_to_a_new_place() { sed -i 's/self.turned == self.turn$/self.turned <= self.turn/' crates/ui/src/input_method/typing.rs; }
plant_fixed_cell_is_overwritten() { sed -i 's/column < columns \&\& self.data.can_edit(row, column)/column < columns \&\& self.data.can_edit(column, row)/' crates/ui/src/table/sheet/edit.rs; }
plant_pasted_cells_fall_off_the_sheet() { sed -i 's/row < rows \&\& column < columns/row <= rows \&\& column < columns/' crates/ui/src/table/sheet/edit.rs; }
plant_kept_rows_scroll_away() { sed -i 's/let up = if row < kept { 0 }/let up = if row > kept { 0 }/' crates/ui/src/table/sheet.rs; }
plant_typed_text_is_dropped() { sed -i 's/if self.data.text(row, column) != \*new =>/if self.data.text(row, column) == *new =>/' crates/ui/src/table/sheet/edit.rs; }
plant_paste_has_no_end() { sed -i 's/if count > MOST_CELLS {/if count > MOST_BYTES {/' crates/ui/src/table/sheet/exchange.rs; }
plant_peak_is_lost() { sed -i 's/if point.1 > few.high.1.1 {/if point.1 > few.high.1.1 \&\& few.count < 9 {/' crates/ui/src/chart/data.rs; }
plant_old_points_are_kept() { sed -i 's/self.points.drain(..old.max(over).min(self.points.len()));/self.points.drain(..over.min(old).min(self.points.len()));/' crates/ui/src/chart/data.rs; }
plant_bars_do_not_stand_on_zero() { sed -i 's/let zero = (self.has_zero || self.is_bars()).then_some/let zero = (self.has_zero \&\& self.is_bars()).then_some/' crates/ui/src/chart.rs; }
plant_line_has_dark_corners() { sed -i 's/\*dark = (\*dark).max(coverage(reach + 0.5 - away));/*dark = dark.saturating_add(coverage(reach + 0.5 - away));/' crates/base/src/lines.rs; }
plant_password_window_has_a_line_out() { sed -i 's/if spot.is_some()$/if spot.is_none()/' crates/ui/src/input_method/typing.rs; }
plant_labels_lie_over_each_other() { sed -i 's/if is_whole \&\& has_room {/if is_whole || has_room {/' crates/ui/src/labels.rs; }
plant_letters_stay_behind() { sed -i 's/Some(drawn) => Some(Drawn { place: letters.place, ..drawn }),/Some(drawn) => Some(drawn),/' crates/x11/src/film.rs; }
plant_saves_over_what_others_wrote() { sed -i 's/if there != known {/if there.length != known.length {/' crates/document/src/save.rs; }
plant_saves_over_a_save_of_the_moment() { sed -i 's/^    if is_known {/    if !is_known {/' crates/document/src/save.rs; }
plant_saved_file_loses_permissions() { sed -i 's/of.permissions().mode() & RWX/of.permissions().mode() \& RWX \& 0o600/' crates/document/src/save.rs; }
plant_second_name_keeps_the_old_text() { sed -i 's/let why = if old.state.nlink() > 1 {/let why = if old.state.nlink() > 9 {/' crates/document/src/save.rs; }
plant_own_save_is_told_as_news() { sed -i 's/seen: Seen::Is(saved.version),/seen: known.seen,/' crates/document/src/lib.rs; }
plant_replaced_file_is_not_heard() { sed -i 's/| WatchFlags::MOVED_TO$/| WatchFlags::MOVED_FROM/' crates/document/src/watch.rs; }
plant_left_text_is_offered_twice() { sed -i 's/FlockOperation::NonBlockingLockExclusive/FlockOperation::NonBlockingLockShared/' crates/document/src/recovery.rs; }
plant_copies_are_for_all_to_see() { sed -i 's/recursive(true).mode(0o700)/recursive(true).mode(0o755)/' crates/document/src/recovery.rs; }
plant_saved_text_leaves_a_copy() { sed -i 's|        self.remove_name(&self.text_name())?;|        self.remove_name(\&self.new_name())?;|' crates/document/src/recovery.rs; }
plant_other_end_of_utf16() { sed -i 's/copied().flat_map(u16::to_be_bytes)/copied().flat_map(u16::to_ne_bytes)/' crates/document/src/encoding.rs; }
plant_line_ends_come_twice() { sed -i 's/Self::Dos => new.replace("\\r\\n", "\\n").into(),/Self::Dos => new.replace("\\r\\n", "\\r").into(),/' crates/ui/src/editor/shared.rs; }
plant_stray_line_end_is_seen() { sed -i 's/^const UNSEEN: &str = "\\u{1}";/const UNSEEN: \&str = "\\u{c}";/' crates/ui/src/editor.rs; }
plant_emptied_file_is_told_at_once() { sed -i 's/News::Changed(text) => text.text.is_empty(),/News::Changed(text) => text.is_guess,/' crates/document/src/watch.rs; }
plant_forme_talks_for_ever() { sed -i 's/if self.messages > MESSAGES ||/if self.messages > MESSAGES.saturating_mul(9) ||/' crates/forme/src/answer.rs; }
plant_clipboard_set_twice() { sed -i 's/std::mem::replace(&mut self.has_copied, true)/std::mem::replace(\&mut self.has_copied, false)/' crates/forme/src/answer.rs; }
plant_every_request_as_long_as_a_file() { sed -i 's/if length > most(kind) {/if length > most(3) {/' crates/forme/src/message.rs; }
plant_rest_of_a_message_is_passed_over() { sed -i 's/if self.0.is_empty() { Ok(()) } else/if self.0.len() < 2 { Ok(()) } else/' crates/bytes/src/parts.rs; }
plant_heading_beside_a_state() { sed -i 's/^            \&\& !state.as_slice().is_empty()/            \&\& state.as_slice().len() > 4096/' crates/forme/src/request.rs; }
plant_part_of_a_change_is_left_out() { sed -i 's/let rows = Rect::new(0, changed.y(), all.w(), changed.h());/let rows = Rect::new(0, changed.y(), all.w(), changed.h().min(9));/' crates/forme-program/src/stage.rs; }
plant_map_keys_come_after_the_lock() { sed -i 's/let keys: HashMap<u8, u8> = HashMap::new();/let keys: Option<HashMap<u8, u8>> = None;/' crates/forme-program/src/serve.rs; }
plant_slices_learn_nothing() { sed -i 's/self.costs.insert(kind, right.max(least)/self.costs.insert(kind, right.min(least)/' crates/forme-program/src/slice.rs; }
plant_two_colors_of_one_name() { sed -i 's/f("light", &mut self.light);/f("face", \&mut self.light);/' crates/ui/src/theme.rs; }
plant_missing_characters_are_not_told() { sed -i 's/if found.is_none() && !stock/if found.is_some() \&\& !stock/' crates/ui/src/fonts.rs; }
plant_last_picture_shows_through() { sed -i 's/^        self.pixels.clear();/        self.pixels.truncate(count);/' crates/base/src/canvas.rs; }
plant_asking_ends_for_good() { sed -i 's/^        self.files = 0;/        self.fonts = 0;/' crates/forme-program/src/desk.rs; }
plant_page_says_too_much() { sed -i 's/limits::MESSAGES.saturating_sub(LAST_MESSAGES)/limits::MESSAGES.saturating_add(LAST_MESSAGES)/' crates/forme-program/src/desk.rs; }
plant_one_font_comes_many_times() { sed -i 's/if self.to_ask.is_empty() || !self.asked.is_empty() {/if self.to_ask.is_empty() || self.asked.len() > 99 {/' crates/forme-program/src/stage.rs; }
plant_image_addresses_have_no_end() { sed -i 's/if bytes > limits::IMAGE_BYTES {/if bytes > limits::MESSAGE_BYTES {/' crates/forme-program/src/desk.rs; }
plant_click_opens_what_nobody_saw() { sed -i 's/self.address.clone().filter(|_| is_seen)/self.address.clone().filter(|_| is_seen || self.since.is_some())/' crates/chase/src/chase.rs; }
plant_click_opens_another_address() { sed -i 's/Some(link) if link == address.as_str() => {/Some(link) if address.as_str().len() > 1 => {/' crates/chase/src/chase.rs; }
plant_any_key_fills_the_clipboard() { sed -i 's/Board::Clipboard if allowed.may_copy =>/Board::Clipboard if !allowed.is_file =>/' crates/chase/src/chase.rs; }
plant_image_after_a_look_beside() { sed -i 's/self.wants.is_late |= is_file;/self.wants.is_late |= is_file \&\& bytes.is_some();/' crates/chase/src/chase.rs; }
plant_file_starts_formes_for_ever() { sed -i 's/self.in_a_row < IN_A_ROW \&\& self.recent.len() < RECENT/self.in_a_row < IN_A_ROW || self.recent.len() < RECENT/' crates/chase/src/ends.rs; }
plant_new_room_overtakes_a_click() { sed -i 's/after.all(|(waiting, _)| newest(waiting).is_some())/after.any(|(waiting, _)| newest(waiting).is_some())/' crates/chase/src/queue.rs; }
plant_unlocked_forme_is_told_of_the_file() { sed -i 's/Ok(lockdown::is_confined(self.child.id()))/Ok(!lockdown::is_confined(self.child.id()))/' crates/chase/src/line.rs; }
plant_back_is_lost_when_it_ends() { sed -i 's/state.as_slice().clone_into(\&mut file.state);/file.state.extend(state.as_slice().first());/' crates/chase/src/chase.rs; }
plant_click_opens_a_hundred_links() { sed -i 's/match allowed.link.take() {/match allowed.link.clone() {/' crates/chase/src/chase.rs; }
plant_menu_comes_unasked() { sed -i 's/if !std::mem::take(\&mut allowed.may_open_menu) {/if std::mem::replace(\&mut allowed.is_file, false) {/' crates/chase/src/chase.rs; }
plant_state_of_another_day_is_early() { sed -i 's/is_late: !file.state.is_empty(),/is_late: file.name.is_empty(),/' crates/chase/src/chase.rs; }
plant_empty_page_is_a_sign_of_life() { sed -i 's/patch.is_some() \&\& (has_file || forme.is_open);/patch.is_some() \&\& (has_file || forme.fonts == 0);/' crates/chase/src/chase.rs; }
plant_closed_view_waits_for_its_process() { sed -i 's/if let Some(line) = held.1.take() {/if let (false, Some(line)) = (held.0, held.1.take()) {/' crates/chase/src/line.rs; }
plant_link_beside_is_followed() { sed -i 's/ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_MAGICLINKS/ResolveFlags::BENEATH | ResolveFlags::NO_XDEV | ResolveFlags::NO_MAGICLINKS/' crates/chase/src/beside.rs; }
plant_hidden_names_beside_are_given() { sed -i 's/is_fine = !path.is_empty() \&\& !path.iter().skip(is_way).any(is_hidden);/is_fine = !path.is_empty() \&\& !path.iter().skip(is_way).all(is_hidden);/' crates/chase/src/beside.rs; }
plant_host_reads_without_end() { sed -i 's/find(allowance.left())/find(allowance.left().max(1 << 30))/' crates/chase/src/finder.rs; }
plant_login_name_looks_like_a_server() { sed -i 's/server.rsplit(.@.).next()/server.split(\x27@\x27).next()/' crates/chase/src/chase.rs; }
plant_state_gone_to_is_of_today() { sed -i 's/self.wants.is_late |= !self.states.iter().any(|said| said == state);/self.wants.is_late |= self.states.iter().any(|said| said == state);/' crates/chase/src/chase.rs; }
plant_marking_text_opens_a_link() { sed -i 's/filter(|_| !is_right \&\& far <= STILL)/filter(|_| !is_right || far <= STILL)/' crates/chase/src/chase.rs; }
plant_a_strangers_forme_counts() { sed -i 's/stat.st_uid != 0 \&\& stat.st_uid != self.user {/stat.st_uid != 0 \&\& stat.st_uid == self.user {/' crates/ui/src/embed/installed.rs; }
plant_a_forme_that_others_can_write() { sed -i 's/mode.contains(Mode::WOTH) ||/mode.is_empty() ||/' crates/ui/src/embed/installed.rs; }
plant_group_of_two_may_write() { sed -i 's/|all| all.is_empty() || all == name/|all| !all.is_empty() || all == name/' crates/ui/src/embed/installed.rs; }
plant_list_of_people_is_not_seen() { sed -i 's/matches!(list, Err(/matches!(list, Ok(_) | Err(/' crates/ui/src/embed/installed.rs; }
plant_start_by_the_path() { sed -i 's/Command::new(format!("\/proc\/self\/fd\/{}", checked.as_raw_fd()))/Command::new(path)/' crates/ui/src/embed/installed.rs; }
plant_called_by_a_number() { sed -i 's/args_os().next().map/args_os().nth(1).map/' crates/forme-program/src/serve.rs; }
plant_link_leads_out_of_the_check() { sed -i 's/Some(Component::RootDir) => way.truncate(1),/Some(Component::RootDir) => way.truncate(2),/' crates/ui/src/embed/installed.rs; }
plant_entry_with_arguments() { sed -i 's/^            _ => false,/            _ => true,/' crates/ui/src/embed/installed.rs; }
plant_drag_lost_in_translation() { sed -i 's/drag: self.drag.map(|drag| drag.map(translate)),/drag: self.drag.map(|drag| drag.map(translate)).filter(|_| false),/' crates/ui/src/view.rs; }
plant_webp_lies_on_its_side() { sed -i 's/turn = exif.map_or(Turn::NONE, Turn::of_exif);/turn = exif.map_or(Turn::NONE, |_| Turn::NONE);/' crates/image/src/file.rs; }
plant_image_spoils_the_measure() { sed -i 's/if std::mem::take(\&mut self.is_odd) {/if std::mem::take(\&mut self.is_odd) \&\& took == 0 {/' crates/forme-program/src/slice.rs; }
plant_no_webp_beside() { sed -i 's/bytes.get(8..12) == Some(b"WEBP")/bytes.get(8..12) == Some(b"WEBQ")/' crates/chase/src/beside.rs; }
plant_clear_pixels_give_colour() { sed -i 's/^        0 => \[0; 4\],/        0 => [blue, green, red, 0],/' crates/ui/src/subtitle_pictures.rs; }
plant_pictures_made_at_each_layout() { sed -i 's/Arc::ptr_eq(\&made.image, \&picture.image) \&\& made.part == part/Arc::ptr_eq(\&made.image, \&picture.image) \&\& made.part != part/' crates/ui/src/subtitle_pictures.rs; }
plant_colour_lost_in_rounding() { sed -i 's/\*largest = largest.saturating_add(left);/*largest = largest.saturating_sub(left);/' crates/ui/src/subtitle_pictures.rs; }
plant_another_window_stays_old() { sed -i 's/^        self.known != self.shared.number()$/        self.known > self.shared.number()/' crates/ui/src/editor.rs; }
plant_view_slips_when_text_comes_above() { sed -i 's/if is_known \&\& self.position > 0 \&\& self.goes_to.is_none() {/if is_known \&\& self.position < 0 \&\& self.goes_to.is_none() {/' crates/ui/src/editor.rs; }
plant_undone_mark_stays() { sed -i 's/^        self.undone = None;/        self.undone = self.undone.or(None);/' crates/ui/src/editor/shared.rs; }
plant_heights_go_to_the_wrong_piece() { sed -i 's/known.map_or_else(|| self.guess.height(piece), |height| \*\*height)/known.map_or_else(|| self.guess.height(piece), |height| height.saturating_add(1))/' crates/ui/src/editor/heights.rs; }
plant_changes_in_any_order() { sed -i 's/if bytes.start > bytes.end || start < last {/if bytes.start > bytes.end || end < last {/' crates/ui/src/editor/shared.rs; }
plant_caret_within_a_character() { sed -i 's/            let byte = text.stop_at(moves.of(caret.place.byte, false));/            let byte = moves.of(caret.place.byte, false);/' crates/ui/src/editor/carets.rs; }
plant_undo_leaves_the_new_line_ends() { sed -i 's/        if let Some((before, _)) = step.ends {/        if let Some((_, before)) = step.ends {/' crates/ui/src/editor/shared.rs; }
plant_one_waiter_for_each_document() { sed -i 's/let mut hub = match there.take() {/let mut hub = match there.take().filter(|_| false) {/' crates/document/src/watch.rs; }
plant_others_lock_ends_recovery() { sed -i 's/Err(Errno::ACCESS | Errno::PERM | Errno::LOOP | Errno::ISDIR | Errno::NXIO) => {/Err(Errno::ACCESS | Errno::PERM | Errno::ISDIR | Errno::NXIO) => {/' crates/document/src/recovery.rs; }
plant_cleared_copy_comes_back() { sed -i 's/                (changed, copies.unwritten) = (None, None);/                changed = None;/' crates/document/src/recovery.rs; }
plant_in_place_is_not_foretold() { sed -i 's/        return Ok(Some(InPlace::OtherNames));/        return Ok(None);/' crates/document/src/save.rs; }
plant_tab_comes_in_from_anywhere() { sed -i 's/let over = over.filter(|over| over.formats.contains(\&\*TAB));/let over = over.filter(|over| !over.formats.is_empty());/' crates/ui/src/tabs.rs; }
plant_tab_leaves_at_escape() { sed -i 's/(ended.is_ok() \&\& end != DragEnd::Cancelled)/(ended.is_ok() || end == DragEnd::Cancelled)/' crates/ui/src/tabs.rs; }
plant_letting_go_is_giving_up() { sed -i 's/        self.stage = Stage::Over(DragEnd::Nowhere);/        self.stage = Stage::Over(DragEnd::Cancelled);/' crates/x11/src/drag.rs; }
plant_asked_once_and_for_all() { sed -i '0,/                self.now = moment;/s//                self.now = self.now.or(moment);/' crates/ui/src/program.rs; }
plant_dead_watcher_is_used() { sed -i 's/Some(hub) if !hub.thread.is_finished() => hub,/Some(hub) if !hub.thread.is_finished() || hub.last > 0 => hub,/' crates/document/src/watch.rs; }
plant_late_marks_are_beside_old_lines() { sed -i 's/        follow(\&mut marks, of.text(), \&self.text, \&moves.ready());/        follow(\&mut marks, of.text(), \&self.text, \&Moves::default());/' crates/ui/src/editor/beside.rs; }
plant_marks_stay_when_lines_come() { sed -i 's/        beside::follow(\&mut self.line_marks, \&old, \&self.text, \&moves);/        beside::follow(\&mut self.line_marks, \&old, \&old, \&moves);/' crates/ui/src/editor.rs; }
plant_mark_of_the_first_part_only() { sed -i 's/let to = self.shown.partition_point(|shown| shown.line < lines.end);/let to = from.saturating_add(lines.len());/' crates/ui/src/editor/beside.rs; }
plant_press_on_a_mark_is_one_on_the_text() { sed -i 's/            Some(number) if button == Button::Left \&\& count < 2 => {/            Some(number) if button == Button::Left \&\& count < 1 => {/' crates/ui/src/editor/beside.rs; }
plant_column_of_one_piece() { sed -i 's/        let own = own.saturating_add(pieces);/        let own = own.max(pieces);/' crates/ui/src/editor/text.rs; }
plant_size_is_seen_at_the_next_width() { sed -i 's/let made_for = Some((room, self.size, self.tab_width, measure.generation()));/let made_for = Some((room, None, self.tab_width, measure.generation()));/' crates/ui/src/editor.rs; }
plant_keyboard_is_told_twice() { sed -i 's/                if self.focused != Some(id) {/                if self.is_open(id) {/' crates/ui/src/program.rs; }
plant_window_takes_what_is_the_widgets() { sed -i 's/        if self.anywhere.as_ref().is_some_and(|rule| takes(\&rule.accept)) {/        if self.anywhere.is_some() {/' crates/ui/src/drag.rs; }
plant_own_window_is_shown_as_a_target() { sed -i 's/entry.ui.has_own_drag = true;/entry.ui.has_own_drag = false;/' crates/ui/src/program.rs; }
plant_own_drag_is_never_over() { sed -i 's/ui.has_own_drag = false;/ui.has_own_drag = true;/' crates/ui/src/program.rs; }
plant_pointer_says_no_though_it_is_fine() { sed -i 's/actions.first().copied().filter(|_| is_fine)/actions.first().copied().filter(|_| !is_fine)/' crates/x11/src/display.rs; }
plant_tab_is_put_one_too_far() { sed -i 's/if from < gap { gap.saturating_sub(1) }/if from < gap { gap.saturating_sub(0) }/' crates/ui/src/tabs.rs; }
plant_tab_types_all_its_spaces() { sed -i 's/stop.saturating_sub(column.checked_rem(stop).unwrap_or(0))/stop.saturating_sub(column.checked_rem(1).unwrap_or(0))/' crates/ui/src/editor/indent.rs; }
plant_line_after_the_selection_goes_in() { sed -i 's/self.text.line_start(last) == bytes.end;/self.text.line_start(last) > bytes.end;/' crates/ui/src/editor/indent.rs; }
plant_lines_done_again_are_not_selected() { sed -i 's/                Some(after) => self.set_places(after),/                Some(after) => self.set_places(\&[(after.len(), after.len())]),/' crates/ui/src/editor.rs; }
plant_line_ends_alone_are_not_told() { sed -i 's/            self.log.add(0..0, "");/            self.undone = None;/' crates/ui/src/editor/shared.rs; }
plant_narrow_tabs_are_wide() { sed -i 's/        text.tab_width(self.tab_width)/        text.tab_width(self.tab_width.max(8))/' crates/ui/src/editor.rs; }
plant_undo_brings_one_caret_back() { sed -i 's/                self.set_places(\&before);/                self.set_places(before.get(..1).unwrap_or_default());/' crates/ui/src/editor.rs; }
plant_selections_that_touch_are_one() { sed -i 's/bytes.start == own.end \&\& (caret.is_single() || before.is_single())/bytes.start == own.end \&\& (bytes.end >= own.end || before.is_single())/' crates/ui/src/editor/carets.rs; }
plant_lines_pasted_go_to_each() { sed -i 's/    (lines.len() == count).then_some(lines)/    (lines.len() > count).then_some(lines)/' crates/ui/src/editor/carets.rs; }
plant_column_takes_short_lines() { sed -i 's/if all.iter().any(|caret| !caret.is_single()) {/if all.iter().all(|caret| !caret.is_single()) {/' crates/ui/src/editor/carets.rs; }
plant_column_ends_with_a_paste() { sed -i 's/Some(column) => column.pressed.is_some(),/Some(column) => column.pressed.is_none(),/' crates/ui/src/editor/carets.rs; }
plant_carets_share_a_column() { sed -i 's/            if !keeps_goal {/            if keeps_goal {/' crates/ui/src/editor/carets.rs; }
plant_places_do_not_move_each_other() { sed -i 's/            end.saturating_sub(last.gone).saturating_add(last.come)/            end.saturating_sub(last.gone.max(last.come))/' crates/ui/src/editor/follow.rs; }
plant_line_after_a_block_is_in_it() { sed -i 's/            Some((Before::Piece(before), height)) if before <= at => height,/            Some((Before::Piece(before), height)) if before < at => height,/' crates/ui/src/editor/heights.rs; }
plant_block_stays_at_its_byte() { sed -i 's/self.text.line_start(self.text.line(moves.of(byte, true)))/self.text.line_start(self.text.line(moves.of(byte, true).min(byte)))/' crates/ui/src/editor/block.rs; }
plant_button_of_a_block_let_go_beside_it() { sed -i 's/let message = self.on_block.as_ref().filter(|_| is_on);/let message = self.on_block.as_ref().filter(|_| is_on || number < 9);/' crates/ui/src/editor/block.rs; }
plant_block_stays_out_of_sight() { sed -i 's/            self.position = self.position.max(bottom.saturating_sub(page)).min(top);/            self.position = self.position.max(bottom.saturating_sub(page).min(0)).min(top);/' crates/ui/src/editor/block.rs; }
plant_long_line_is_copied_for_each() { sed -i 's/(length <= self.max.max(self.text.len())).then(|| self.text.part(bytes))/(length > 0).then(|| self.text.part(bytes))/' crates/ui/src/editor/carets.rs; }
plant_line_taken_out_is_drawn_at_the_caret() { sed -i 's/        self.changed(cx, \&before, text).redraw()$/        self.changed(cx, \&before, text)/' crates/ui/src/editor/indent.rs; }
plant_redo_draws_the_caret_only() { sed -i '/if self.turn_forward() {/{n;s/.redraw()$//}' crates/ui/src/editor/input.rs; }
plant_half_a_text_stays_behind_the_old() { sed -i 's/    file.set_len(end)?;/    file.set_len(end.max(file.metadata()?.len()))?;/' crates/document/src/save.rs; }
plant_writes_into_what_others_wrote() { sed -i 's/Ok(known.is_none() || place::is_same/Ok(known.is_none() || length > 0 || place::is_same/' crates/document/src/save.rs; }
plant_stamp_of_the_same_tick_is_believed() { sed -i 's/age.is_some_and(|age| age > tick)/age.is_some_and(|age| age > tick.min(TICK))/' crates/document/src/place.rs; }
plant_look_believes_any_stamp() { sed -i 's/filter(|stamp| stamp.is_sure(version.length, began))/filter(|stamp| version.length > 0 || stamp.is_sure(0, began))/' crates/document/src/lib.rs; }
plant_torn_changes_are_believed() { sed -i 's/let is_whole = version(id, number, body).hash == /let is_whole = version(id, number, body).hash >= /' crates/document/src/recovery/changes.rs; }
plant_saved_text_leaves_its_changes() { sed -i 's/        self.remove_name(&self.changes_name())$/        self.remove_name(\&self.new_name())/' crates/document/src/recovery.rs; }
plant_changes_outgrow_the_text() { sed -i 's/(count <= MOST_CHANGES \&\& end <= self.whole)/(count <= MOST_CHANGES \&\& end >= self.end)/' crates/document/src/recovery/disk.rs; }
plant_changes_count_a_line_end_as_one() { sed -i 's|chunks.narrow(end)|chunks.narrow(1)|' crates/ui/src/editor/since.rs; }
plant_held_button_of_a_block_stays_grey() { sed -i 's/painter.low_button(button, words, is_down, cx.enabled, theme);/painter.low_button(button, words, is_down \&\& number > 9, cx.enabled, theme);/' crates/ui/src/editor/block.rs; }
plant_block_without_a_text_has_a_line() { sed -i 's/let lines = if has_text { layout.size().h() } else { 0 };/let lines = if has_text || y > 0 { layout.size().h() } else { 0 };/' crates/ui/src/editor/block.rs; }
plant_strange_thing_is_closed_at_once() { sed -i 's/^        drop(begun);/        drop(begun.map(thread::JoinHandle::join));/' crates/guest/src/aside.rs; }
plant_last_word_is_lost() { sed -i 's/Err(Errno::INTR | Errno::CONNRESET) => continue,/Err(Errno::INTR) => continue,/' crates/guest/src/line.rs; }
plant_guest_knocks_on_and_on() { sed -i 's/std::mem::replace(\&mut self.was_knocked, true)/std::mem::replace(\&mut self.was_knocked, false)/' crates/guest/src/host.rs; }
plant_guest_answers_nobody() { sed -i 's/Word::Said(_) | Word::Done { .. } if !self.has_asked/Word::Done { .. } if !self.has_asked/' crates/guest/src/host.rs; }
plant_guest_talks_for_ever() { sed -i 's/self.begun.messages >= limits::MESSAGES$/self.begun.messages >= limits::ANSWER/' crates/guest/src/host.rs; }
plant_guest_hands_over_too_much() { sed -i 's/self.begun.handed.len() > limits::HANDED;/self.begun.handed.len() > limits::MESSAGES;/' crates/guest/src/host.rs; }
plant_honest_guest_says_too_much() { sed -i 's/all.0 < limits::MESSAGES$/all.0 <= limits::MESSAGES/' crates/guest/src/guest.rs; }
plant_child_has_the_line() { sed -i 's/rustix::io::fcntl_dupfd_cloexec(\&given, 3)?/rustix::io::dup(\&given)?/' crates/guest/src/guest.rs; }
plant_made_up_answer_names_a_process() { sed -i 's/if asked == number /if asked != number /' crates/guest/src/process.rs; }
plant_two_speak_on_a_line() { sed -i 's/^            ) => \*known == sender,$/            ) => known.is_init() == sender.is_init(),/' crates/guest/src/process.rs; }
plant_copy_can_be_changed() { sed -i 's/checked(strange, FIXED | SealFlags::WRITE, most)?/checked(strange, FIXED, most)?/' crates/guest/src/memory.rs; }
plant_length_of_a_memory_is_believed() { sed -i 's/if found != bytes {/if found > bytes {/' crates/guest/src/memory.rs; }
plant_knock_in_an_answer_is_lost() { sed -i 's/^            self.is_to_knock = true;/            self.is_to_knock = false;/' crates/guest/src/guest.rs; }
plant_picture_beside_its_memory() { sed -i 's/|memory| bytes <= \*memory)/|memory| bytes.min(1) <= *memory)/' crates/guest/src/open.rs; }
plant_memory_gone_under_a_picture() { sed -i 's/^                    if self.pictures.is_empty() {/                    if self.pictures.len() < 9 {/' crates/guest/src/open.rs; }
plant_memories_without_end() { sed -i 's/self.memories.len() < limits::MEMORIES/self.memories.len() < limits::MESSAGES/' crates/guest/src/open.rs; }
plant_popup_outlives_what_it_is_on() { sed -i 's/popup != number \&\& !gone.contains(on);/popup != number || gone.contains(on);/' crates/guest/src/open.rs; }
plant_guest_hears_a_wrong_end() { sed -i 's/Came::End => return self.end(Why::Closed),/Came::End => return Asked::End(Why::Nonsense),/' crates/guest/src/guest.rs; }
plant_guest_menu_opens_unasked() { sed -i 's/self.is_focused \&\& std::mem::replace(\&mut self.has_acted, false)/self.is_focused || std::mem::replace(\&mut self.has_acted, false)/' crates/ui/src/embed/popups.rs; }
plant_guest_tip_opens_anywhere() { sed -i 's/^            self.is_under_pointer$/            self.is_under_pointer || popup.on == 0/' crates/ui/src/embed/popups.rs; }
plant_old_answer_closes_a_view() { sed -i 's/^        if self.closing != Closing::Asked(ask) {/        if Closing::Asked(ask) == Closing::No {/' crates/ui/src/embed.rs; }
plant_guest_hears_keys_of_the_host() { sed -i "s/^            't' | 'w' | 'n' => true,/            't' | 'n' => true,/" crates/ui/src/embed.rs; }
plant_unused_key_comes_back_elsewhere() { sed -i 's/Returned::Key(..) if self.focus != Some(raw) => {}/Returned::Key(..) if self.focus.is_none() => {}/' crates/ui/src/embed.rs; }
plant_release_is_dropped_for_keys() { sed -i 's/if self.0.len() < MOST || !is_input(\&question) {/if self.0.len() < MOST || is_input(\&question) {/' crates/ui/src/embed/queue.rs; }
plant_unsaved_goes_with_its_host() { sed -i 's/^        self.event(app, id, Event::CloseRequested, None)?;/        self.close(id);/' crates/ui/src/program.rs; }
plant_unsaved_view_may_be_closed() { sed -i 's/^            entry.leave = Leave::Kept;/            entry.leave = if entry.modal { Leave::Kept } else { Leave::Allowed };/' crates/ui/src/program.rs; }
plant_rows_beside_a_change_are_lost() { sed -i 's/ui.expose(Rect::new(0, damage.y(), size.w(), damage.h()));/ui.expose(damage);/' crates/ui/src/served.rs; }
plant_picture_for_a_closed_menu_is_said() { sed -i 's/^            self.open.hear(&question);/            self.open.hear(\&Question::Speak {});/' crates/guest/src/guest.rs; }
plant_unready_view_hears_that_it_is_closed() { sed -i 's/^        if self.closing != Closing::Ready {/        if self.closing == Closing::Leaving {/' crates/ui/src/embed.rs; }
plant_line_ends_before_it_hears_of_closing() { sed -i 's/Response::none().timer(LEAVES, LEAVING)/Response::none().timer(LEAVES, LEAVING.min(Duration::ZERO))/' crates/ui/src/embed.rs; }
plant_those_before_one_that_stays_are_closed() { sed -i 's/|embed| !matches!(embed.closing, Closing::Asked(_))) {/|embed| matches!(embed.closing, Closing::Stays)) {/' crates/ui/src/embeds.rs; }
plant_two_pictures_of_one_in_an_answer() { sed -i 's/ \&\& self.pictures.insert(\*on)$/ \&\& (self.pictures.insert(*on) || *on == 0)/' crates/guest/src/open.rs; }
plant_requests_without_end() { sed -i 's/self.asks.len() < limits::ASKS/self.asks.len() < limits::MESSAGES/' crates/guest/src/open.rs; }
plant_silent_program_is_waited_for() { sed -i 's/.timer(NEVER_CAME, COMING)/.timer(ASK_AGAIN, COMING)/' crates/ui/src/embed.rs; }
plant_tip_goes_with_another_menu() { sed -i 's/if gone.contains(\&popup.on) {/if popup.number > number || gone.contains(\&popup.on) {/' crates/ui/src/served.rs; }
plant_host_closes_what_nobody_was_asked_about() { sed -i 's/^        if is_told \&\& self.leave(id) == Leave::Allowed {/        if is_told \&\& self.leave(id) != Leave::Asked {/' crates/ui/src/program.rs; }
plant_guest_that_hangs_keeps_the_keys() { sed -i 's/^        if self.hangs \&\& matches!(event, ViewEvent::Key(..)) {/        if self.hangs \&\& matches!(event, ViewEvent::Cancelled) {/' crates/ui/src/embed.rs; }
plant_host_that_is_gone_answers_nobody() { sed -i 's/^        let gone = self.asks.extract_if(.., |_, ask| ask.0 == id);/        let gone = self.asks.extract_if(.., |_, ask| ask.0 != id);/' crates/ui/src/program.rs; }
plant_keys_after_the_word_are_closed_with_it() { sed -i 's/^        if is_work \&\& self.leave(id) == Leave::Allowed {/        if is_work \&\& self.leave(id) == Leave::Kept {/' crates/ui/src/program.rs; }
plant_keys_that_wait_follow_the_word() { sed -i 's/match self.queue.pop(is_shut) {/match self.queue.pop(is_shut \&\& self.hangs) {/' crates/ui/src/embed.rs; }
plant_menu_is_used_after_the_word() { sed -i 's/^        if !self.is_shut() {/        if !self.is_shut() || self.is_under_pointer {/' crates/ui/src/embed.rs; }
plant_user_is_asked_twice() { sed -i 's/ else if closing == Closing::No \&\& waits_for.is_none() {/ else if closing == Closing::No {/' crates/ui/src/embeds.rs; }
plant_program_is_ended_without_asking() { sed -i 's/^            if is_end \&\& is_asked \&\& !embed.end_program() {/            if is_end \&\& !embed.end_program() {/' crates/ui/src/embed/help.rs; }
plant_title_looks_like_another() { sed -i 's/EmbedNews::Title(in_sight(title.as_str()))/EmbedNews::Title(title.as_str().to_owned())/' crates/ui/src/embed.rs; }
plant_letter_of_a_password_is_sent() { sed -i 's/(self.is_moving || waits())/(self.is_moving \&\& waits())/' crates/ui/src/embed/typing.rs; }
plant_unsure_key_is_sent() { sed -i 's/if self.is_ready \&\& self.is_unsettled \&\& is_written_in(window) {/if self.is_ready \&\& !self.is_unsettled \&\& is_written_in(window) {/' crates/ui/src/input_method/typing.rs; }
plant_words_for_a_place_that_was_left() { sed -i 's/self.spot.is_some() \&\& field == self.field {/self.spot.is_some() \&\& field <= self.field {/' crates/ui/src/served.rs; }
plant_space_ends_the_program() { sed -i 's/if button == end \&\& !is_asked {/if button == end \&\& is_asked {/' crates/ui/src/embed/help.rs; }
plant_any_number_opens_the_door() { sed -i 's/if said == secret \&\& handed.len() == 1/if said.len() == secret.len() \&\& handed.len() == 1/' crates/guest/src/door.rs; }
plant_goes_where_nobody_is() { sed -i 's/let is_ours = matches!(peek_first(line), Some(First::Ours(_)));/let is_ours = matches!(peek_first(line), Some(First::Ours(_) | First::Other(_)));/' crates/guest/src/guest.rs; }
plant_next_host_does_not_know_of_changes() { sed -i 's/for news in std::mem::take(&mut self.told) {/for news in std::mem::take(\&mut self.told).into_iter().take(1) {/' crates/ui/src/served.rs; }
plant_accent_holds_a_space() { sed -i 's/if !is_mark(accent) || /if is_mark(accent) || /' crates/text/src/rich.rs; }
plant_goes_to_a_host_that_is_gone() { sed -i 's/    is_ours \&\& poll(&mut wait, \(.*\)) == Ok(0)$/    is_ours \&\& poll(\&mut wait, \1).is_ok()/' crates/guest/src/guest.rs; }
plant_old_host_hears_new_words() { sed -i 's/!said.is_known_to(self.knows)/!said.is_known_to(self.knows.max(KNOWS))/' crates/guest/src/guest.rs; }
plant_old_guest_is_greeted_at_length() { sed -i 's/self.line.send(first_to(knows), None);/self.line.send(first_to(knows.max(1)), None);/' crates/guest/src/host.rs; }
plant_released_message_is_changed() { sed -i 's/10 Least { width: Side, height: Side, }/10 Least { height: Side, width: Side, }/' crates/guest/src/answer.rs; }
plant_old_question_brings_the_view_forward() { sed -i 's/Said::Asking { ask } if self.closing != Closing::Asked(ask) =>/Said::Asking { ask } if Closing::Asked(ask) == Closing::No =>/' crates/ui/src/embed.rs; }
plant_going_home_counts_as_closing() { sed -i 's/^        self.event(app, id, Event::Active(false), moment)?;/        self.event(app, id, Event::CloseRequested, moment)?;/' crates/ui/src/program.rs; }
plant_old_guest_is_sent_home() { sed -i 's/^        let is_too_old = self.has_come() \&\& .*/        let is_too_old = false;/' crates/ui/src/embed/moving.rs; }
plant_view_leaves_while_it_is_closed() { sed -i 's/work.filter(|_| self.window.is_some() \&\& self.ask.is_none())/work.filter(|_| self.window.is_some())/' crates/ui/src/served.rs; }
plant_dropped_window_goes_elsewhere() { sed -i 's/^            None if options.at_pointer => {/            None if options.popup => {/' "$window"; }
plant_dialog_stays_above_the_old_host() { sed -i 's/^        if let Some(window) = self.shown(id) {/        if let Some(window) = self.shown(id).filter(|_| false) {/' crates/ui/src/app.rs; }
plant_popup_keys_go_astray() { sed -i 's/let is_held = self.grab(id, Shared { mouse: true, keys: false })?;/let is_held = self.grab(id, Shared { mouse: true, keys: true })?;/' "$window"; }
plant_window_stays_too_small() { sed -i 's/fixed.unwrap_or_else(|| now.max(min))/fixed.unwrap_or_else(|| now.max(now))/' "$window"; }
plant_number_past_its_range() { sed -i 's/number.value = to.clamp(number.least, number.most);/number.value = to.clamp(number.least, number.most.max(9999));/' crates/ui/src/number.rs; }
plant_theme_name_leads_away() { sed -i "s/!name.contains('\/')/!name.contains('|')/" crates/x11/src/settings.rs; }
plant_nearer_menu_passed_over() { sed -i 's/            if menu_of(node, raw).is_some() {/            if menu_of(node, raw).is_some() \&\& node.parent.is_none() {/' "$ui"; }
plant_ellipsis_cuts_the_copy() { sed -i 's/at <= out.start || at >= out.end)/at <= out.start || at > self.text.len())/' crates/ui/src/paint.rs; }
plant_shared_letter_clicks() { sed -i 's/if found.len() == 1 {/if !found.is_empty() {/' "$ui"; }
plant_secret_shows_its_words() { sed -i 's/if count == 2 \&\& !is_secret {/if count == 2 \&\& !(is_secret \&\& count > 2) {/' "$ui"; }
plant_tip_takes_the_pointer() { sed -i 's/version.is_some_and(|version| version.major_version >= 2)/version.is_some_and(|version| version.major_version >= 20)/' "$window"; }
plant_tip_stays_in_the_way() { sed -i 's/^            Event::Pressed(..) | Event::Key(..) | Event::Wheel(..) | Event::WheelAside(..)$/            Event::Pressed(..) | Event::Key(..) | Event::PointerLeft | Event::WheelAside(..)/' "$ui"; }
plant_cut_label_says_nothing() { sed -i 's/any(|line| font.width(line) > room)/any(|line| font.width(line) > room.saturating_mul(2))/' crates/ui/src/widget.rs; }
plant_appears_again_and_again() { sed -i 's/if let Some(id) = self.started_with.take() {/if let Some(id) = self.started_with.clone() {/' "$window"; }
plant_unused_token_kept() { sed -i 's/if !\*self.is_used.get_mut() {/if *self.is_used.get_mut() {/' crates/ui/src/launch.rs; }
plant_quote_ends_a_name() { sed -i "s/if c == '\"' || c == /if c == '|' || c == /" crates/x11/src/startup.rs; }
plant_drag_loses_its_release() { sed -i 's/Shared { mouse: false, keys: false }/Shared { mouse: true, keys: false }/' "$window"; }
plant_drop_reported_as_moved() { sed -i 's/let action = if took { self.atoms.XdndActionCopy }/let action = if took { self.atoms.XdndActionMove }/' crates/x11/src/drags.rs; }
plant_drop_nobody_agreed_to() { sed -i 's/over.seen().filter(|_| over.accepted.is_some())/over.seen().filter(|_| over.last.is_some())/' crates/x11/src/drags.rs; }
plant_no_forgets_what_was_given() { sed -i 's/None if self.given => self.lose(),/None if self.given \&\& self.owed > 0 => self.lose(),/' crates/x11/src/drag.rs; }
plant_forgotten_request_gets_data() { sed -i 's/^        self.answer(None);/        self.answer(Some(Vec::new()));/' crates/ui/src/drag.rs; }
plant_action_not_offered() { sed -i 's/Self::Yes(action) if over.actions.contains(&action) => Some(action),/Self::Yes(action) if !over.actions.is_empty() => Some(action),/' crates/ui/src/drag.rs; }
plant_drift_scrolls_back() { sed -i 's/if gesture.rival >= gesture.led.min(TURN) {/if gesture.rival >= gesture.led.min(TURN) \/ 64 {/' crates/x11/src/wheel.rs; }
plant_size_in_whole_pixels() { sed -i 's/f32::from(self.0) \/ 64.0/(f32::from(self.0) \/ 64.0).round()/' crates/text/src/font.rs; }
plant_settings_padding_forgotten() { sed -i 's/self.take(length.wrapping_neg() % 4)?;/self.take(length.wrapping_neg() % 2)?;/' crates/x11/src/settings.rs; }
plant_drag_jumps_early() { sed -i 's/&& x < place.x().saturating_add(place.w().min(width) \/ 2)/\&\& x < place.right()/' "$tabs"; }
plant_page_left_showing() { sed -i 's/                node.visible = visible;/                node.visible |= visible;/' "$tabs"; }
plant_menu_refused_while_held() { sed -i 's/let pointer = if self.wheels.is_some() {/let pointer = if self.wheels.is_none() {/' "$window"; }
plant_lost_test() { sed -i 'N;/^#\[test\]\nfn a_picture_has_its_header/s/^#\[test\]\n//;P;D' crates/base/tests/canvas.rs; sed -i 's/^fn a_picture_has_its_header/#[expect(dead_code, reason = "planted")]\n&/' crates/base/tests/canvas.rs; }
