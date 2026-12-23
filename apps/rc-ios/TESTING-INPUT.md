# iOS 1.3.7 — remote input acceptance

Use a real iPad or iPhone, a Windows host and a disposable document. Do not use real credentials or private content. Record device, OS, host revision and IPA build. A simulator pass does not verify injection, peripherals, IME behavior or haptics.

## Native Multi-Touch

- [ ] With an older, read-only or Mac host that does not advertise touch, the switch is unavailable. Both mouse-based modes still work.
- [ ] On a capable Windows host, use More Options → Native Multi-Touch. Test single tap, long press, pinch, two independent drags and partial finger lifts in a multi-touch viewer. Check up to ten contacts as hardware permits. No extra left clicks, local pinch or three-finger keyboard toggle.
- [ ] Zoom and pan before switching modes. Check all four corners and letterboxing. Touching a black bar must not open a target. Moving a captured finger outside must still release it.
- [ ] While touching, put down a Pencil, switch modes, switch displays, open Control Center, background and reconnect. No stuck contacts. Pencil pressure and physical mouse clicks still work. The toolbar exits native mode without replacing the default.

## Physical gamepads

- [ ] Without ViGEmBus, confirm the driver state, dismiss the install prompt and verify no install starts. On a test PC where installation is authorized, accept and verify success or actionable failure. A stale confirmation must not install on a new session.
- [ ] With a driver installed, pair a Bluetooth or USB extended gamepad. Check P1 in the sheet, close it and use `joy.cpl` to test sticks (up is positive), deadzone, both triggers, D-pad, buttons and simultaneous presses. System-reserved keys may not be delivered by iOS.
- [ ] Connect up to four controllers. Disconnect a middle player, reconnect and check that surviving players keep their slots. Disconnect all; no active virtual gamepad should remain. Check unplug during stick movement.
- [ ] Test left and right motors separately on supported hardware, zero strength, disabled rumble and a pad without haptics. Verify no iPhone/iPad vibration fallback, no vibration after disconnect and no cross-player feedback.
- [ ] While holding a button, open More Options, disable forwarding, return to Hub, switch displays, background and reconnect. No delayed axis reports or stuck buttons on the old or new host.

## Draft and Direct IME

- [ ] Leave an unsent draft, select Direct in the shortcut row and verify the draft stays local. Type Latin text, Chinese pinyin candidates, kana, emoji, a paste with tabs/newlines and repeated identical words. Only the committed text appears, once. Return, empty Backspace and sticky Ctrl+C must not send the old draft. Switch back and verify the draft is intact.
- [ ] Start composing without committing. Click a second text field using trackpad, direct touch, native touch, Pencil and an external mouse. No stale candidate may reach either target. Immediately type after a trackpad tap; the click precedes the first character, which must not disappear.
- [ ] Repeat during keyboard dismissal, automatic IME focus changes, Control Center, display switch and reconnect. Verify no stale input, no duplicate Return, no focus loop and no edits to another host's draft. Test narrow Split View and large text.
