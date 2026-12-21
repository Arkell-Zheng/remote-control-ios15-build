# Relative mouse lock — iPad hardware checks

Use a real iPad, a Bluetooth or USB mouse and a Windows session. Simulator input does not validate pointer capture.

1. Open the remote desktop full screen. In **More Options**, select **Lock External Mouse**. In a 3D viewport, drag repeatedly in one direction: rotation must continue past the iPad's screen edges. Moving up/right must move up/right. Changing the view zoom must not change the delta gain.
2. Check slow movement, left/right/middle, both side buttons if present, vertical and horizontal wheel, and keyboard modifiers. A single click or notch must not be sent twice. No absolute jump should precede a drag or scroll.
3. Tap hardware **Esc** to open a remote menu. The host must receive one press and release, including when Shift is held. A short press must not request local unlock. Hold **Esc** for one second while holding another key and a mouse button: capture must end, no key may repeat or remain pressed, and the same host request must not recapture. Repeat with **Unlock Mouse**, unplugging the mouse and opening Control Center. Verify normal toolbar, pointer, touch and Pencil input after unlocking.
4. Try without a mouse and in Split View. A denied request must not trap input or send relative movement. Reconnection or returning from the background must not silently re-enable capture.
5. Switch hosts or monitors, disconnect, and open PiP after unlocking. In every case any captured movement from the previous session must be ignored.
6. Lock manually while the cursor is visible, then enter a game that hides it. Opening the menu should pause capture when the cursor returns and the host exits relative mode. Moving over the menu must show one native pointer. Resuming the game should recapture the same mouse. Repeat after cancelling resume in More Options, unplugging the mouse, switching displays and backgrounding: these must discard the paused manual lock.
7. Release Esc before one second, then wait two seconds. Try again with Esc interrupted by Control Center. Neither case should fire a delayed unlock in a subsequent capture.
8. While manually locked with the pointer hidden, hold Esc through the game menu opening. Even if the menu restores the cursor immediately on key-down, holding for one second must disarm manual resume. A short press should pause capture while the menu is visible instead.
