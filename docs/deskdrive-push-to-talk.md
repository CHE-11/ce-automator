# DeskDrive push-to-talk plan

During play, **hold Space to talk and release to send**. A physical Space press immediately silences the agent and cancels the current turn and pending desktop actions. The session stays in play. A quick tap can interrupt without submitting a command.

## Input and recording rules

| Situation | Space behavior | DeskDrive session mic |
| --- | --- | --- |
| In play, waiting or working | Consume Space across the desktop, even with another app focused. Interrupt on the first down event. | Open only for the hold. |
| Space released | End the hold and submit any speech once. | Close immediately, before waiting for recognition or a reply. |
| Paused, starting, stopped or editing a DeskDrive command | Pass Space through normally. | Closed. |
| Muted or text-only during play | Keep the interruption gesture available. | Closed even while held. |

No automatic pickup, background level monitoring, pre-roll or voice-triggered interruption. Starting or resuming a session never opens the device. A separate, explicitly started settings mic test must not run alongside a session.

## Implementation checklist

- [x] **Route physical Space through the Windows input hook.** In `src-tauri/crates/deskdrive/src/desktop/win32/input.rs`, handle down and up before ordinary user-activity processing. Limit suppression to the playing DeskDrive session. Ignore injected input and repeated downs. Consume the matching release even if play ended during the hold. Require a fresh press after resuming. Keep the hook nonblocking and deliver ordered events to the controller.
- [x] **Interrupt on key-down.** In `control/owner.rs` and `control/owner/dialogue.rs` under the same crate, stop playback and flush queued audio immediately, without waiting for speech detection, device startup or a network response. Reuse turn cancellation, withdraw pending approvals, cancel queued work and prevent late audio, results or actions from the old turn from taking effect. Keep history and play state. The Tauri `desk_drive::interrupt()` ends the session and must stay separate.
- [x] **Give each hold exclusive ownership of capture.** Gate every `listen()` and `capture_16k()` path, including retries and turn completion. In `audio/native.rs` and its recorder, release the input stream on key-up. Muting samples alone leaves the device active. Tag events by session and hold so a late device open closes immediately and an old release cannot close a newer hold.
- [x] **Finalize once on release.** Separate device shutdown from recognition. Drain only samples recorded during the hold, finish local transcription or explicitly end the streaming audio turn, then submit once. Silence detection must never start capture or send mid-hold. Drop empty holds. A new press supersedes unfinished recognition from the previous turn.
- [x] **Fail closed.** Abort and discard an unfinished hold on pause, edit, stop, mute, device change, hook loss or session failure. Detect a missed release using physical key state. Reset the meter and require another press. If opening the mic fails, keep the old reply stopped and show the error. Ordinary focus changes between desktop apps must preserve the hold.
- [x] **Show real mic state.** Expose capture state through `src-tauri/src/desk_drive/mod.rs` and the shared session type. Update `DeskDriveHud.page.tsx` and the preview to show “Hold Space to talk” when idle and “Recording · Release to send” only during capture. Explain that Space is reserved across apps during play and pausing restores typing. Remove conflicting automatic interruption and hands-free resume guidance in `PerformanceSettings.tsx`. Preserve existing saved settings while making Space mandatory.

## Acceptance checks

- [x] With a mock recorder, assert zero opens on start, resume, ambient speech, playback and retries. Check one open and close per valid hold, zero frames outside it and one submission per spoken hold for both speech paths.
- [x] Test repeat keys, injected Space, rapid taps, release before the first mock packet, missed release, pause while held, mute, device failure and session restart. Verify a stale reply cannot resume playback or execute a pending action.
- [x] Run DeskDrive Rust tests, Rust checks and Typescript Check. Use the native Tauri app and Passage to inspect HUD state and errors with simulated states.
- [ ] Verify physical Space with a second app focused, including suppression during play and normal typing in the command editor and while paused.
- [ ] With other mic users closed, verify Windows shows no DeskDrive mic use between holds. Interrupt audible speech and pending work with a silent tap, then hold to give a new instruction. Confirm playback stops on press, the old work stays canceled and the session accepts the new turn without resuming manually.

## Verification notes

The Windows session buffers audio in memory until release. A hold exceeding five minutes is discarded to bound memory use. The missed-release fallback checks Windows key state after 1.5 seconds without a repeat. Test long holds on keyboards with repeat disabled.

The DeskDrive library, control and interactive performance suites passed (279 passed, 7 ignored). Cargo check and Typescript Check passed. Passage rendered the real HUD with simulated idle, recording, muted and paused states. Mock tests cover the key hook, both speech paths, silence, stale responses, canceled approvals and session restart. The remaining physical checks require a hardware key press, Windows microphone indicator and audible provider reply. Include release while the device is still opening.
