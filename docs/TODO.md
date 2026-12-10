# TODO: stage show

Working list for the stage model (`sc-stage`, `StageGenerator`, the Stage tab).
Each item says what "done" means and how it is checked. Same rules as the
rest of the repo: no invented interfaces, every address carries a
verification state, every number in the docs comes from a test.

State on 2026-12-10, PR #3 (`feat/stage-model-slices-groups-patterns`):
the engine plays a stage show on the clock and sends it to lamps (DMX) and
video slices (OSC), verified end to end over real UDP on Linux, macOS and
Windows. The desktop app can edit the rig and patterns but cannot run a show.

---

## Next step: run the show from the desktop app

Goal: in the Stage tab, call cues on the beat, ride the energy, and see what
the rig is doing, against the engine that is actually sending.

### 0. Decide before building (blocking)

- [ ] **One home for patterns.** They live twice today: `StageMap.patterns`
      (edited by the Stage tab, saved in profiles) and `StageShow.patterns`
      (read by the player). Proposal: drop `StageShow.patterns`, the player
      reads `map.patterns`. Patterns belong to the rig, looks and cues to the
      show. Done when only one field exists and old configs still load
      (serde default plus a migration test).
- [ ] **One stage, not two.** The desktop keeps its own `AppState.stage`;
      the engine has `cfg.stage.map`. Proposal: `cfg.stage` is the truth, the
      Stage tab reads and writes it through Tauri commands, `AppState.stage`
      goes away. Done when editing a placement in the UI changes what
      `status.stage.levels` is keyed on, without a restart.

### 1. Tauri side (`apps/desktop/src-tauri/src/main.rs`)

- [ ] `stage_show_get` / `stage_show_set`: looks, cues, event bindings,
      phrase advance. `set` validates (every look names an existing pattern,
      every cue an existing look, every binding an existing cue) and returns
      the errors instead of storing a broken show.
- [ ] `stage_outputs_get` / `stage_outputs_set`: universe to output id, slice
      output, slice address template, frame rate. Refuse unknown output ids
      (the engine's `set_stage` already does).
- [ ] `stage_apply`: build `StageSettings`, call `Engine::set_stage`,
      persist the config. **Never arms anything**; outputs stay as they are.
- [ ] Cue and energy go through the existing `command` call:
      `{cmd: "stage_go", arg: "<cue id>"}`, `{cmd: "stage_energy", arg: 0.4}`,
      `{cmd: "stage_energy", arg: null}` for back to the analyser.

### 2. Types and simulation (`types.ts`, `api.ts`)

- [ ] TS types for `StageShow`, `Look`, `LookLayer`, `Density`, `Cue`, `Go`,
      `CueList`, `StageStatus`, mirroring serde exactly (`Go` is tagged with
      `at`, `CueEvent` is snake_case). A Rust test serialises one of each and
      the TS mock embeds that JSON, so a renamed field fails a test.
- [ ] Browser simulation: the mock status carries a `stage` block that moves:
      cue, pending cue with its beat, energy, levels computed by the existing
      `stepAt` mirror. Enough to judge the panel without an engine.

### 3. The panel (`components/Stage.tsx`, or a new `StageShow.tsx`)

- [ ] **Cue buttons**, one per cue, in list order. The current cue lit; a
      pending cue blinks and shows when it lands ("bar 33", "in 3 beats").
      Keyboard 1 to 9 for the first nine cues.
- [ ] **Energy**: a meter for the analyser's value, a fader that takes over,
      and an "Auto" button that hands back (`stage_energy: null`). The status
      already says which one is in charge (`energy_override`).
- [ ] **Live levels** on the existing canvas map and room plan: fill each
      element with its level and colour from `status.stage.levels`.
- [ ] **Look editor**: layers with pattern, level, colour, density low/high.
- [ ] **Cue editor**: name, look, go (now, beat, bar, phrase with bars), the
      event bindings (drop, break, silence, phrase end) and "advance every N
      bars".
- [ ] **Output mapping**: per universe found on the rig, a dropdown of the
      configured Art-Net/sACN outputs; one for the slice OSC output and the
      template. Warn when a universe has no output (it is silently not sent).

### 4. Profiles

- [ ] Looks, cues and the output mapping travel in `StageProfile`, so an
      event series gets its whole show back (agreed scope, item 4). Matching
      stays by id, then label, then screen, as for placements.

### 5. Verification

- [ ] `cargo test --workspace`, clippy clean on all touched crates.
- [ ] Rust test: `stage_show_set` refuses a cue that names a missing look.
- [ ] Browser simulation screenshot (vite build, Playwright, headless Chrome)
      of the panel with a pending cue and the energy fader taken over.
- [ ] CI green on all six jobs (the desktop app only builds in CI here).
- [ ] Docs: STATUS.md § J rows for the panel move from ❌ to ✅ or 🟡 with
      what was actually checked; nothing claimed for a real night.
- [ ] On the laptop, not the club machine: load the four-bar preset, arm the
      Art-Net output, call a cue, watch the bars. Record the result in
      STATUS.md with date and Arena/console versions.

---

## Backlog (agreed scope, not started)

- [ ] **Resolume FFGL plugin**: per-slice masking and placement (StageFlow
      style), speed and delay as plugin parameters, receives the slice OSC.
      Native work; verifiable only in Resolume on the laptop.
- [ ] **Clip export**: a pattern rendered as an image sequence at the
      composition size, for BPM-synced playback in Resolume without SYNC CORE
      running. Video output must stay unchanged.
- [ ] **MVR import/export** of fixture positions for MagicQ and visualisers.
- [ ] **USITT ASCII cue export** for MagicQ; Onyx has no show import (only
      patch XML and Reaper marker CSV), so Onyx gets a patch plus a cue sheet.
- [ ] **Latency compensation UI** (item 5, nice to have): per-element
      `latency_ms` is in the model and the player, no field in the UI.

## Known weak points

- [ ] **Unreproduced test failure**: one of eight full `cargo test
      --workspace` runs on 2026-12-10 reported failures that seven reruns did
      not show. Which test is unknown. Suspects: the timing-bound end-to-end
      tests on a 2-core machine. Loop the suite, capture the name, fix or
      widen with a reason.
- [ ] **Energy is a heuristic** (silence 0, break 0.3, groove 0.7, plus kick
      density). Never judged on a real night. Record a set, log the value
      against the music, tune or replace.
- [ ] **`inject` (a whole new Lumiverse) crashed Arena 7.29 twice**; only
      `add_to_lumiverse` is confirmed. Either find Arena's `idHash` rule or
      remove `inject` from the UI path.
- [ ] `render_slices` counts `{index}` over all slices, so with
      `physical_only` the first sent slice may be `/2/`. Decide whether index
      means "position in the file" (stable across settings) or "position
      among sent slices", document it, test it.
- [ ] `thin()` decides what to switch off by comparing float levels for
      equality; two layers that put the same level on one element can switch
      each other's element off. Track ownership per layer instead.
- [ ] `layer_at` resolves every step of a pattern on every frame to collect
      leads. Fine for tens of elements; measure with a few hundred pixels.
- [ ] The slice OSC address is user-mapped and has never been received by
      Resolume or MadMapper. First real receiver goes into INTEGRATIONS.md.
