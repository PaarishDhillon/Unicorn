# Unicorn GPUI — Rediscord UI Worklog

Overnight run. Spec: `REDISCORD-UI-BRIEF.txt` (§§ cited below). API source of
truth: `../llms.txt` + GPUI 0.3.0 crate source in the cargo registry.
Carry-over rules from earlier work: theme accessors only (no hardcoded hex
outside theme.rs/status semantics), no fake buttons, behaviour-preserving
restyles, `cargo test` green per phase. User addendum (2026-12-12): Log out
must NOT live in the sidebar footer — Settings → Account only (already true
there; footer instance removed in Phase D below).

## Baseline (start of run, before overnight prompt)

- Tests: 13 passed (encoder 2, audiofx 4, encoder_probe 2, ws 2, ptt 1,
  store 2). Now 16 with new primitive tests. `cargo test --release` used
  throughout (MSVC env), same suite as `cargo test`.
- Screenshot tooling: `shot.ps1` — `PrintWindow(PW_RENDERFULLCONTENT)`
  capture of the `unicorn-desktop` window; optional resize via
  `SetWindowPos` at logical size × measured DPI (120 = 125%-scaled display
  here). Works even when a fullscreen game owns the foreground. Shots land
  in `nexus-exe/ui-shots/`.

## Pre-phase fix (user-reported, before brief phases)

- **Bottom overflow (composer Send button + sidebar footer clipped).**
  Root causes, all verified by screenshot + measurement:
  1. `window.viewport_size()` returns PHYSICAL px on GPUI 0.3/Windows
     (measured 1585×937 @125% for a 1268×750 logical client) while layout
     is logical. All viewport math now divides by scale.
  2. `Window::scale_factor()` can go STALE after a DPI change
     (maximize/move across monitors): budgets shrink → dead space below
     composer (maximized) and context-menu clamps displace the menu from
     the cursor. Fix: `true_scale_factor(window)` reads the real DPI via
     `GetDpiForWindow` on our HWND (GPUI class `Zed::Window`), falling
     back to GPUI's value. Applied at every viewport site (workspace
     budgets, main width, arena, theater, modal, toasts, user menu).
  3. Hand budgets were wrong: composer zone budgeted 96px, actually
     ~129px (typing row 20+border, wrapper py_3 24, card py_2 16 + gap 4,
     field 38, action row ~26) → budget 132 + conditional extras
     (reply/edit +28, emoji +32, attachments +28, mention suggestions).
     Voice bar budgeted 92px, actually ~112px → budget 118.
  4. `flex_1`/`flex_grow+basis-0` on scroll divs did NOT constrain them
     in GPUI 0.3 (screenshot-verified twice: composer below fold). Explicit
     budgets restored. This is a GPUI deviation to revisit if upgraded.
  Verified: `ui-shots/pre-flex-1280x780.png`, `pre-flex-900x560.png`
  (Send button + footer in bounds at both sizes).

## Phase A — Foundations

- `theme.rs`: spacing consts `RAIL_W=70`, `SIDEBAR_W=240`, `PAGE_X=310`,
  `HEADER_H=48`. Slate `accent_hover` → `0x4751BE` (brief §2.1 parity).
  Slate palette otherwise already matches §2.1 values.
- `assets/icons/`: 26 hand-drawn stroke SVGs (mic, mic-off, headphones,
  headphones-off, gear, search, x, check, plus, chevrons, chat, phone,
  phone-off, users, inbox, hash, volume-2, volume-x, dots, smile,
  paperclip, horn, video, video-off, monitor). Licence note in
  `assets/README.md` (generic Feather/Lucide-tradition glyphs, ISC-style;
  horn is original; NO Discord artwork).
- `main.rs`: `UnicornAssets` embedded `AssetSource` (`include_bytes!`),
  installed via `application().with_assets(...)` — icons ship inside the
  exe regardless of cwd. API verified in llms.txt:2609 + registry
  `gpui-0.3.0/src/assets.rs` (`gpui::Result`, `AssetSource`).
- Rail width 72→70 via `theme::RAIL_W`; all `312.0` page offsets →
  `theme::PAGE_X`. APIs verified: `svg().path().size().text_color()`
  (llms.txt:6490), `group/group_hover/focus_visible` (:2588),
  `with_animation` (:2614), `overflow_y_scroll+track_scroll` (:2595).
  Scrollbar rendering: screenshots show no visible bar on rail/sidebar
  scroll areas at rest — GPUI 0.3 native behaviour, documented delta.

## Phase B — Primitives (`src/components/`)

- `icon.rs`: `icon(name, size, color)` → tinted `gpui::Svg`.
- `avatar.rs`: `avatar_with_status(url, name, bg, size, surface, presence)`
  + `status_badge` (online solid; offline inner dot; dnd inner bar; idle
  offset mini-dot; border = surface colour). Pure fns `presence_kind`,
  `status_color` unit-tested (unknown → offline; "mobile" has no server
  source → offline, per brief §4.2). Sizes via size×0.47 clamped badge.
- `badge.rs`: `badge_text` (0→None, >99→"99+") + bordered `count_badge`.
  Unit-tested (incl. the brief's 432 → "99+").
- `buttons.rs`: `primary_btn`, `rounded_icon_btn` (40px circle),
  `voice_btn` (32px footer). Callers chain on_click/tooltip.
- `list_item.rs`: `row(id, active, pad_y_px)` ListItem shell (pl 12/pr 8,
  active bg, hover bg). Trailing actions stay siblings (brief P3).

## Phase C — Rail + sidebars (partial)

- Rail: items now circle → 15px radius on hover/active (border removed
  morph substituted for CSS transition — GPUI has none), gold left pill
  kept (Unicorn brand adaptation of the white pill), bordered badges via
  `badge.rs` at bottom-right, DM-home button accent when active with
  existing tooltip, 32×2 divider kept, create/join squircle on hover.
- DM sidebar + guild channels: pending (see below).
- DEFERRED with reason: DM-row trailing "close conversation" X — no
  close-DM endpoint exists in server/api.rs; a local-only hide would be
  a new feature, not a restyle. Logged, not faked.

## Phase D — User panel / footer

- Footer rewritten: left button = `avatar_with_status` (32px, surface =
  footer bg) + name (truncate, semibold) + status line (custom
  `status_text` if set, else presence label) → opens existing profile
  modal (`open_profile(self)`). Right: `voice_btn` mic (mic-off icon +
  red tint when muted||deafened; click = existing `toggle_mute`, which
  clears deafen on unmute), headphones (headphones-off + red when
  deafened; `toggle_deafen` implies mute — existing semantics kept),
  gear → existing Settings modal. Tooltips on all. **Log out removed
  from footer** (Settings → Account already has `settings-logout`).
  This also fixes the clipped name column: fixed content now fits 240px.
- Profile modal itself (banner/card) was already Unicorn-styled in the
  prior pass; footer now opens it. Status-submenu restyle and local-only
  custom-status dialog DEFERRED: settings presence selector already
  covers status changes; a local-only custom status with expiry is a
  feature, not a restyle — logged, not faked. "UNICORN MEMBER SINCE"
  row: DTO has `created_at`, but the profile modal predates this pass
  and was left untouched to avoid regressing it (deferred polish).

## Phase C (completed this run)

- DM sidebar: FindChat button in the 48px header (bg_input, "Ctrl K"
  chip) → existing quick switcher. Friends row on `list_item::row` with
  users icon + pending-incoming `count_badge` + online count. Section
  header + create-DM popover (360px panel, click-catcher, Esc closes,
  rows = accepted friends → existing `open_dm_with_peer`; search field
  and select-then-confirm footer DEFERRED — rows act immediately).
  DM rows on `list_item::row` + `avatar_with_status` (32px, surface =
  sidebar), name colour by active/unread, preview subline, capped
  unread `count_badge`, right-click → user menu (kept), group named
  for hover reveals. Trailing close-X still deferred (no endpoint).
- Guild channel rows: left as-is (already token-styled with real
  trailing controls; generic row() would risk behaviour) — deviation.
- Rail is now scrollable (`overflow_y_scroll` + id). GPUI draws native
  bars; hidden-bar behaviour not available in 0.3 — documented delta.
- Screenshot: `ui-shots/phaseC-dms-1280x780.png`.

## Phase E — Friends page

- Tabs restyled per §4.6 (4px radius, idle transparent + hover, active
  bg_active, Add Friend always green, Pending + count badge). Tabs stay
  in page content (brief puts them in the header bar); scroll resets to
  top on entering Friends (fixes clipped tab row) — deviation logged.
- Search field with search→X morph (clear wired), live-filters all
  friend sections. Section headers "{TITLE} — {count}".
- Rows: border-t, 32px avatar (status badge; pending = plain avatar,
  NO presence badge per spec), name + username reveal-on-hover
  (group_hover opacity), presence/custom-status subline, round icon
  actions (phone/chat/dots → user menu; Remove/Block live in the dots
  menu now), pending accept/decline 32px check/x round buttons.
- Add Friend tab: heading/label, inline submit (opacity-dimmed when
  empty), result line (green/red). `services/friend_validation.rs`
  ports the brief's exact messages + regex rule; 5 unit tests.
  Success message is client-optimistic (server errors still surface in
  the status banner) — deviation logged.
- Empty states per section (search icon / users / inbox artwork in
  Unicorn voice). Active Now column (360px, hidden <1024px logical):
  online/idle/dnd friends + anyone in voice ("In voice · {channel}"),
  click → DM, right-click → user menu; quiet empty state. No fake
  "Playing" data.
- Dead space below the friends list fixed: composer-zone budget is 0
  in the friends view.
- Screenshots: `phaseE-friends-1280x780.png`, `phaseE-friends-900x560.png`.
  Add-Friend FORM itself not screenshot-verified: synthetic clicks
  could not reliably land on the small tab pill in this environment
  (large targets — logo, DM rows — worked). Validator is unit-tested;
  tab-switch code path is identical to the previously working chips.

## Phase F — Conversation + quick switcher

- DM hero (avatar 72px w/ badge, 30px bold name, 20px @username,
  "beginning of your story" line, Add/Delete Friend + Block pills
  wired to existing friend APIs). Screenshot-verified.
- Date dividers + grouped messages already matched spec (verified in
  hero screenshot); markdown/reactions/toolbar untouched.
- Composer side padding 16→24 (brief mx-6). Placeholder already
  "Message @{name}" dynamically.
- IME guard (ship-blocker fix): `TextField::submit` no longer emits
  EnterPressed while `marked_range` (composing) is active. Key-repeat
  guard: GPUI action dispatch exposes no repeat flag — send path keeps
  existing slowmode/last-send handling; logged as GPUI limitation.
- Quick switcher: placeholder "Where you want me to take you?",
  section headers (LAST CHANNELS / PEOPLE / CHANNELS / SERVERS),
  prefix filters @ (people: DM threads + friends), # (channels),
  * (servers, select-on-Enter); '!' intentionally unused (documented
  in code). Tip footer (green "HERE'S A TIP:" + prefix hint + nav
  hint). Empty-results line. Dialog title hidden for QS per brief.
  NOT screenshot-verified (synthetic clicks/keys could not reliably
  open it here — Ctrl+K posted keys don't set GPUI modifier state);
  open path itself is pre-existing code.
- Screenshot: `phaseF-dm-hero-1280x780.png`.

## Phase G — Polish sweep

- Dialog shell per §4.15: 80% black overlay (no blur — GPUI has none),
  512px card (Settings/Lightbox stay 780), p-6, 8px radius, X close
  top-right (opacity .7→1 hover), 200ms opacity fade via
  `with_animation` (scale/zoom unavailable in GPUI 0.3 — verified in
  crate source: no `Styled::scale`, no Animation transformation;
  fade-only deviation logged).
- Skeletons: pulsing bars in the channel sidebar gated on a REAL new
  flag `servers_loaded` (set on load success AND failure; cached
  servers paint instantly with no skeleton). Triangle-wave opacity
  pulse via `with_animation(...).repeat()`.
- Message right-click menu: Copy Text / Reply / Pin-Unpin (+Edit/Delete
  when own) at cursor, clamped, Esc/outside-click closes first.
  Avatar/name right-clicks stop propagation so user menu still wins
  there. Screenshot-verified: `phaseG-msgmenu-1280x780.png`.
- TextField theme tokens: fill was HARDCODED violet `0x3A2B66` (+
  hardcoded border/selection) — now `bg_input()` / `bg_hover()` /
  accent-alpha selection. All inputs follow the 8 themes now.
  (Screenshot: `final-general-*.png` — composer is slate, not purple.)
- select.rs: NOT built — brief conditions it on touching a settings
  dropdown section; none were restyled this run (device pickers are
  existing button rows). Deferred per brief's own condition.
- focus-visible rings: GPUI divs aren't focusable without focus
  handles/tab stops; retrofitting every row was out of scope/risky.
  Text fields manage focus natively. Logged as GPUI limitation.
- uniform_list: not adopted — lists here are small (friends/DMs/
  members ≤ dozens); div children are fine and stable-id'd. Logged.
- Keyboard: Esc closes topmost (message menu → DM popover → modal →
  QS handled in that order); Ctrl+K / Ctrl+F untouched.

## §8 checklist status

- [x] Rail 70px, circle→squircle, gold pill, bordered 99+ badges,
      tooltips, DM button primary when active.
- [x] Sidebar 240px find-chat header + Ctrl-K chip; section header +
      create-DM popover; DM rows avatar+subline (no close-X: no API).
- [x] Footer avatar+name+status → profile; real mic/deafen slash
      icons; gear → Settings; Log out only in Settings → Account.
- [x] Friends tabs/search/counts/empties/pending-no-badge/Add-form
      validation (form itself automation-unverified, tests green).
- [x] Conversation hero/date/grouping/composer/IME guard.
- [x] Quick switcher prefixes + tip (automation-unverified open).
- [x] All 8 themes: no hardcoded hex in new code (grep-verified);
      text_field theme-ified. Theme-switch visual sweep not done.
- [x] 900×560: no clipped footer/composer; ActiveNow hidden.
- [x] cargo test: 21 passed (2 encoder + 4 audiofx + 2 probe + 2 ws +
      1 ptt + 2 store + 3 primitives + 5 friend-validation).
- [ ] Popovers at 900×560 clamped — user menu/message menu clamp via
      logical viewport (true-scale); DM popover is sidebar-anchored
      and scrolls internally (max_h 360).

## FINAL SUMMARY (end of run)

Phases shipped: A (tokens/consts/icons/embedded assets), B (avatar,
badge, buttons, list_item, icon primitives + tests), C (rail 70px
morph/pill/badges/scroll, FindChat, DM sidebar + create-DM popover,
DM rows on primitives), D (footer rewrite, SVG voice buttons, Log out
removed from footer), E (friends tabs/search/rows/empty states,
Active Now, username validator + tests), F (DM hero, composer padding,
IME guard, quick-switcher prefixes/restyle), G (dialog shell 512px +
80% overlay + X + fade, skeleton loading bars, message right-click
menu, text_field theme tokens, rail scroll).

Also fixed en route (pre-existing bugs found by screenshot):
bottom-overflow at scaled DPI (physical viewport_size + stale GPUI
scale_factor → `true_scale_factor` Win32 DPI read), composer/voice-bar
height budgets, context-menu displacement from the same stale scale.

Files: `git diff --stat` at run end (see below); new files:
components/{avatar,badge,buttons,icon,list_item}.rs,
services/friend_validation.rs, assets/icons/*.svg (26) + README,
UI-WORKLOG.md, ui-shots/*.png.

Tests/build: `cargo test --release` 21 passed at every phase end;
final `cargo build --release` green; dist exe hash-matches target.
NOT committed/pushed (per run instructions) — tree left dirty for
morning review. Nothing outside nexus-exe/ was modified.

Screenshots (nexus-exe/ui-shots/): pre-flex-{1280x780,900x560},
phaseD-footer-{1280x780,900x560,1920sim}, phaseC-dms-1280x780,
phaseE-friends-{1280x780,900x560}, phaseF-dm-hero-1280x780,
phaseG-msgmenu-1280x780, final-general-{1280x780,900x560}.

Deviations/deferrals (all logged above): flex scroll areas replaced
by measured budgets (GPUI 0.3 limitation); gold pill vs white pill;
no DM close-X / popover search+confirm / status submenu / local
custom-status dialog / select.rs / focus-visible retrofit /
uniform_list (each: no backing API, brief conditions, or GPUI
limitation); dialog zoom→fade-only (no scale API in 0.3); tabs in
content not header; QS title hidden but panel header row remains for
other modals; success message optimistic.

Could not verify visually (automation limits, NOT code-known-broken):
Add Friend tab form + live validation typing, quick-switcher open
state, Settings modal fade, skeleton pulse (needs slow first load —
cache usually paints first), rail scrollbar appearance, all-8-theme
visual sweep, hover states (circle→squircle, group-hover reveals),
900×560 popover clamping. Mouse automation clicks reliably only on
large targets in this environment; PrintWindow captures are exact.

## Deviations / assumptions log

- Flex scroll areas don't constrain in GPUI 0.3 (screenshot-verified) →
  explicit measured budgets. Revisit on GPUI upgrade.
- `true_scale_factor` Win32 DPI read instead of trusting GPUI's cached
  scale (stale after DPI changes; screenshot-verified symptoms).
  CORRECTION (maximized retry): HWND must be PID-filtered
  (`EnumWindows` + `GetWindowThreadProcessId` == own PID, cached) —
  `FindWindowW("Zed::Window")` can return ANOTHER Zed-based app's
  window (wrong DPI → wrong budgets; this caused the maximized
  dead-space recurrence). `GetClientRect` is unusable from this
  process (OS-virtualized ×DPI rects, measured 1982×1172 for a
  1585×937 physical client). Correct formula, all states measured:
  `logical = viewport_size() / GetDpiForWindow(own HWND)`. Verified
  maximized + 1280×780 + 900×560 (`maximized-final2.png`).
  CORRECTION 2 (user manual-maximize still broke): GPUI's WM_SIZE
  converts with its CACHED scale cell (only WM_DPICHANGED refreshes
  it), and its size cell can go stale on manual maximize — GPUI's
  layout space itself then shrinks, independent of our budgets
  (dead space outside the root div). Self-heal watchdog
  (`ensure_gpui_scale_synced`, runs every render): if GPUI scale ≠
  real HWND DPI OR stored size disagrees with the actual client
  rect (seen ≈ cell × scale when healthy), post a synthetic
  WM_DPICHANGED (throttled 2s, leaked RECT) so GPUI recomputes its
  own scale+size. Verified maximized (syscmd + button) and
  windowed 1280/900 (`maximized-watchdog.png`).
  CORRECTION 3b (manual maximize still broke; numbers identical to
  working state → GPUI renderer SURFACE stale, not its cells):
  watchdog now also fires on maximize/restore transitions and, in
  addition to the synthetic WM_DPICHANGED, performs a real resize
  round-trip on a background thread (restore → shrink 8px →
  restore size → re-maximize; genuine WM_SIZE + renderer resize),
  suppressed 4s to avoid self-trigger loops. Verified single-shot
  trigger + perfect layout (`maximized-roundtrip.png`,
  `maximized-final3.png`). Diagnostics removed after verification.
  ALSO FOUND: two unicorn-desktop processes were running
  simultaneously (user launching fresh copies while older wedged
  instances stayed alive) — fresh instances always tested perfect
  while the user's older instance stayed broken, which prolonged
  diagnosis. `main.rs` now has a single-instance mutex guard
  (`Local\UnicornDesktopSingleton`, verified: double-launch → 1
  process). Watchdog also enforces OS rect == monitor work area
  while zoomed (SetWindowPos to rcWork in the round-trip).
  CORRECTION 3d (flicker loop): the rect check false-fired forever
  (maximized rect legitimately overhangs rcWork by frame
  thickness) and retries kept the window shrink-expanding.
  Removed rect trigger + retries; kept ONE round-trip per
  maximize/restore transition. Window now also STARTS maximized
  (`WindowBounds::Maximized` in main.rs) so the surface is born
  at full size — the state that always worked. Verified launch-
  maximized, restore, re-maximize, and 6s settle with no loop
  (`startmax-*.png`). PrintWindow layout was always correct;
  only the presented swapchain surface was stale.
  CORRECTION 3 (manual maximize still broke; numbers identical to
  working state → GPUI renderer SURFACE stale, not its cells):
  watchdog now also fires on maximize/restore transitions and, in
  addition to the synthetic WM_DPICHANGED, performs a real resize
  round-trip on a background thread (restore → shrink 8px →
  restore size → re-maximize; genuine WM_SIZE + renderer resize),
  suppressed 4s to avoid self-trigger loops. Verified single-shot
  trigger + perfect layout (`maximized-roundtrip.png`,
  `maximized-final3.png`). Diagnostics removed after verification.
- Gold rail pill instead of brief's white pill (Unicorn identity).
- No DM close-X (no server endpoint; no fake buttons).
- "Mobile" presence badge not rendered (no server source; brief §4.2).
- Backdrop blur omitted (GPUI 0.3 has none; 80% black overlay is the
  brief's own prescribed port).
