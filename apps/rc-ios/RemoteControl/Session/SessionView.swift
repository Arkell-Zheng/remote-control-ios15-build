import SwiftUI
import UIKit

/// Preference key reporting the bottom edge of the open key bar in global coordinates.
private struct TopControlsBottomKey: PreferenceKey {
    static let defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
        value = max(value, nextValue())
    }
}

/// Full-screen remote desktop with the floating toolbar, key bar and the two wheels.
struct SessionView: View {
    @ObservedObject var model: AppModel
    @StateObject private var screen = ScreenController()
    private var gamepads: GamepadController { model.gamepads }
    @StateObject private var modifiers = KeyModifiers()
    @State private var keyBarOpen = false
    @State private var keyBarSystemKeyboard = false
    @State private var keyBarAutoOpened = false
    @State private var toolbarDimmed = false
    @State private var dimWork: DispatchWorkItem?
    @State private var lastToolbarWake: TimeInterval = 0
    @State private var keyboardFrame: CGRect?
    @State private var topControlsBottom: CGFloat = 0
    @State private var hooksOwner = UUID()
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()

            GeometryReader { geo in
                RemoteScreen(
                    model: model,
                    controller: screen,
                    modifiers: modifiers,
                    active: model.layer == .fullscreen,
                    topCoveredInset: keyBarOpen && isStreaming ? max(0, topControlsBottom - geo.frame(in: .global).minY) : 0,
                    keyboardFrame: keyBarOpen && isStreaming ? keyboardFrame : nil,
                    onToggleKeyboard: { handleThreeFingerKeyboard() },
                    onReleaseModifiers: { modifiers.releaseArmed() },
                    onScreenInteraction: { dimToolbar() },
                    latchedModifier: { scan in modifiers.state(scan) != .off }
                )
            }
            .ignoresSafeArea()

            // The animation is scoped to the overlay, so the wheels and toolbar are not faded.
            ZStack {
                if model.hasNoDisplay {
                    Rectangle().fill(.black.opacity(0.8)).ignoresSafeArea()
                    NoDisplayHintContent(model: model)
                        .padding(.horizontal, Theme.Spacing.xl)
                } else if !isStreaming {
                    ConnectingOverlay(model: model)
                }
            }
            .animation(Theme.Motion.fade, value: isStreaming)

            VStack(alignment: .leading, spacing: Theme.Spacing.s) {
                // Toolbar and key bar share one glass container so they sample the same region;
                // the container spacing is below the stack spacing, so they stay separate at rest.
                GlassGroup(spacing: Theme.Spacing.s) {
                    VStack(spacing: Theme.Spacing.m) {
                        SessionToolbar(
                            model: model,
                            screen: screen,
                            gamepads: gamepads,
                            keyBarOpen: keyBarOpen && isStreaming,
                            dimmed: toolbarDimmed && isStreaming,
                            isStreaming: isStreaming,
                            onTouch: { wakeToolbar() },
                            onKeyboard: { toggleKeyBar() }
                        )
                        if keyBarOpen && isStreaming {
                            KeyBar(
                                model: model,
                                modifiers: modifiers,
                                draft: model.draftBinding(for: model.activeDevice?.id ?? ""),
                                focused: $keyBarSystemKeyboard,
                                onClose: { closeKeyBar() },
                                onReleaseFocus: { screen.focusScreen() },
                                beforeRemoteInput: { screen.flushPendingTap() }
                            )
                            .glassMaterializeTransition(fallback: keyBarFallbackTransition)
                        }
                    }
                }
                .background {
                    GeometryReader { proxy in
                        Color.clear.preference(key: TopControlsBottomKey.self, value: proxy.frame(in: .global).maxY)
                    }
                }
                .frame(maxWidth: .infinity)

                // Stats chip stacks under whatever is open, so it never covers the key bar.
                if model.showStatsHud && model.phase == .connected {
                    StatsHud(telemetry: model.telemetry, isEnglish: model.isEnglish)
                        .allowsHitTesting(false)
                }

                if !screen.capturingMouse {
                    hintBannerPill(interactive: true)
                }

                if let req = model.incomingRememberRequest {
                    RememberRequestBanner(
                        device: req,
                        onAgree: { model.agreeRemember(req) },
                        onRefuse: { model.refuseRemember(req) }
                    )
                    .frame(maxWidth: .infinity)
                    .transition(reduceMotion ? .opacity : .move(edge: .top).combined(with: .opacity))
                }
            }
            .opacity(screen.capturingMouse ? 0 : 1)
            .accessibilityHidden(screen.capturingMouse)
            .padding(.top, Theme.Spacing.s)
            .padding(.horizontal, Theme.Spacing.m)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .animation(Theme.Motion.quick, value: model.incomingRememberRequest?.id)
            .animation(Theme.Motion.fade, value: model.hintCode)
            .onPreferenceChange(TopControlsBottomKey.self) { topControlsBottom = $0 }

            if screen.capturingMouse {
                hintBannerPill(interactive: false)
                    .padding(.top, 60)
                    .padding(.horizontal, Theme.Spacing.m)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                    .animation(Theme.Motion.fade, value: model.hintCode)
            }

            if isStreaming && !screen.capturingMouse {
                wheels
            }

            SessionToast(
                message: model.toast,
                clearsWheel: isStreaming && (model.feedbackPrefs.showScrollWheel || (screen.zoomed && model.feedbackPrefs.showPanWheel)),
                bottomObstruction: keyboardObstruction
            )
        }
        .ignoresSafeArea(.keyboard)
        .statusBarHidden(true)
        .persistentSystemOverlays(.hidden)
        .defersSystemGestures(on: .all)
        .onAppear {
            modifiers.model = model
            gamepads.attach(model, owner: hooksOwner)
            model.installInputHooks(
                owner: hooksOwner,
                releasedAll: { [weak m = modifiers, weak pads = gamepads] in
                    m?.forget()
                    pads?.suspendInput()
                },
                pictureChange: { [weak s = screen] in s?.cancelInput() },
                gamepadRumble: { [weak pads = gamepads] token, slot, large, small in
                    pads?.rumble(token, slot: slot, large: large, small: small)
                },
                autoImeAction: { action in handleAutoImeAction(action) }
            )
            modifiers.beforeChange = { [weak s = screen] in s?.flushPendingTap() }
            wakeToolbar()
        }
        .onDisappear {
            dimWork?.cancel()
            dimWork = nil
            modifiers.releaseAll()
            gamepads.detach(owner: hooksOwner)
            model.removeInputHooks(owner: hooksOwner)
        }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillChangeFrameNotification)) { note in
            guard keyBarOpen, isKeyboardNotificationForScreen(note) else { return }
            keyboardFrame = note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect
        }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { note in
            if isKeyboardNotificationForScreen(note) { keyboardFrame = nil }
        }
        .onChange(of: model.gamepadSessionToken) { _ in gamepads.refresh() }
        .onChange(of: model.gamepadRumbleEnabled) { if !$0 { gamepads.stopRumble() } }
        .onChange(of: keyBarOpen) { _ in wakeToolbar() }
        .onChange(of: isStreaming) { streaming in
            if !streaming && keyBarOpen { closeKeyBar(restoreFocus: false) }
        }
        .onChange(of: model.feedbackPrefs.tapTextAutoIme) { enabled in
            if !enabled { keyBarAutoOpened = false }
        }
    }

    @ViewBuilder
    private func hintBannerPill(interactive: Bool) -> some View {
        if isStreaming && model.hintCode == AppModel.lockedHintCode {
            let showUnlock = interactive && model.remoteLocked && model.remoteCanUnlock
            HStack {
                Spacer(minLength: 0)
                HStack(spacing: 8) {
                    Image(systemName: "lock.fill")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.orange)
                    Text(model.tr("已锁屏或正在屏保", "Locked or screensaver"))
                        .font(.caption.weight(.medium))
                        .foregroundStyle(.primary)
                        .lineLimit(1)
                    if showUnlock {
                        if model.hasActiveUnlockCredential {
                            Button(action: model.triggerManualUnlock) {
                                Text(model.tr("解锁电脑", "Unlock Computer"))
                                    .font(.caption.weight(.semibold))
                            }
                            .buttonStyle(.borderedProminent)
                            .controlSize(.mini)
                            .tint(.orange)
                            .buttonBorderShape(.capsule)
                        } else {
                            Button(action: model.triggerManualUnlock) {
                                Text(model.tr("未配置凭据", "Not Set"))
                                    .font(.caption.weight(.medium))
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.mini)
                            .tint(.orange)
                            .buttonBorderShape(.capsule)
                        }
                    }
                }
                .padding(.leading, 12)
                .padding(.trailing, showUnlock ? 6 : 12)
                .padding(.vertical, showUnlock ? 5 : 7)
                .floatingGlass(in: Capsule(), interactive: showUnlock)
                .allowsHitTesting(showUnlock)
                Spacer(minLength: 0)
            }
            .transition(.opacity)
        } else if isStreaming && model.hintCode == AppModel.elevatedHintCode && !model.hintMessage.isEmpty {
            Text(model.hintMessage)
                .font(.caption.weight(.medium))
                .foregroundStyle(.primary)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 14)
                .padding(.vertical, 7)
                .floatingGlass(in: Capsule())
                .frame(maxWidth: .infinity)
                .allowsHitTesting(false)
                .transition(.opacity)
        }
    }

    /// Bottom left: pan wheel while zoomed. Bottom right: scroll wheel. Both stay up while typing.
    private var wheels: some View {
        HStack(alignment: .bottom) {
            if screen.zoomed && model.feedbackPrefs.showPanWheel {
                PanWheel(
                    hapticLevel: model.feedbackPrefs.keyboardWheelHaptic,
                    onPan: { nx, ny, dt in
                        guard isStreaming else { return }
                        dimToolbar()
                        screen.panStep(nx: nx, ny: ny, dt: dt)
                    },
                    onEnd: { screen.panEnded() }
                )
                .frame(width: Theme.Size.wheel, height: Theme.Size.wheel)
                .transition(reduceMotion ? .opacity : .scale(scale: 0.84).combined(with: .opacity))
            }
            Spacer(minLength: 0)
            if model.feedbackPrefs.showScrollWheel {
                ScrollWheel(
                    hapticLevel: model.feedbackPrefs.keyboardWheelHaptic,
                    onStart: {
                        guard isStreaming else { return }
                        dimToolbar()
                        screen.prepareWheel()
                    },
                    onStep: { delta, horizontal in
                        guard isStreaming else { return }
                        dimToolbar()
                        model.bridge.wheel(delta, horizontal: horizontal)
                    }
                )
                .frame(width: Theme.Size.wheel, height: Theme.Size.wheel)
            }
        }
        .padding(.horizontal, Theme.Spacing.xl)
        .padding(.bottom, Theme.Spacing.xl + keyboardObstruction)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
        .animation(reduceMotion ? Theme.Motion.fade : Theme.Motion.quick, value: screen.zoomed)
        .animation(reduceMotion ? Theme.Motion.fade : Theme.Motion.quick, value: model.feedbackPrefs.showPanWheel)
        .animation(reduceMotion ? Theme.Motion.fade : Theme.Motion.quick, value: model.feedbackPrefs.showScrollWheel)
    }

    /// True once the session is connected and the first video frame has arrived.
    private var isStreaming: Bool {
        model.canSendSessionInput
    }

    /// Before iOS 26 the key bar slides down from the toolbar; under Reduce Motion it only fades.
    /// On iOS 26 the system materialize transition is used and adapts by itself.
    private var keyBarFallbackTransition: AnyTransition {
        reduceMotion ? AnyTransition.opacity : AnyTransition.move(edge: .top).combined(with: .opacity)
    }

    private var keyBarAnimation: Animation {
        reduceMotion ? Theme.Motion.fade : Theme.Motion.quick
    }

    private func toggleKeyBar() {
        guard isStreaming else { return }
        if keyBarOpen {
            closeKeyBar()
        } else {
            keyBarAutoOpened = false
            withAnimation(keyBarAnimation) {
                keyBarOpen = true
            }
        }
    }

    private func handleThreeFingerKeyboard() {
        guard isStreaming else { return }
        if keyBarOpen {
            closeKeyBar()
        } else {
            keyBarAutoOpened = false
            withAnimation(keyBarAnimation) {
                keyBarOpen = true
            }
            if model.feedbackPrefs.threeFingerAutoIme {
                keyBarSystemKeyboard = true
            }
        }
    }

    private func handleAutoImeAction(_ action: AutoImePolicy.Action) {
        guard isStreaming, !screen.capturingMouse else { return }
        switch action {
        case .openKeyboard:
            if !keyBarOpen {
                keyBarAutoOpened = true
                withAnimation(keyBarAnimation) {
                    keyBarOpen = true
                }
            }
            keyBarSystemKeyboard = true
        case .closeKeyboard:
            keyBarSystemKeyboard = false
            if keyBarAutoOpened && keyBarOpen {
                closeKeyBar()
            } else {
                keyBarAutoOpened = false
            }
        case .none:
            break
        }
    }

    private func closeKeyBar(restoreFocus: Bool = true) {
        model.retireDirectIme()
        keyBarSystemKeyboard = false
        keyBarAutoOpened = false
        withAnimation(keyBarAnimation) {
            keyBarOpen = false
        }
        keyboardFrame = nil
        modifiers.releaseAll()
        if restoreFocus { screen.focusScreen() }
    }

    private func wakeToolbar() {
        if toolbarDimmed { toolbarDimmed = false }
        if keyBarOpen {
            dimWork?.cancel()
            dimWork = nil
            return
        }
        let now = ProcessInfo.processInfo.systemUptime
        // Pointer movement and wheel repeats can arrive every frame.
        if dimWork != nil && now - lastToolbarWake < 0.1 { return }
        lastToolbarWake = now
        dimWork?.cancel()
        let work = DispatchWorkItem {
            toolbarDimmed = true
            dimWork = nil
        }
        dimWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 2.4, execute: work)
    }

    /// Working on the picture tucks the toolbar away at once, as on Android; only the toolbar
    /// itself, the key bar and the options wake it.
    private func dimToolbar() {
        guard !keyBarOpen else { return }
        dimWork?.cancel()
        dimWork = nil
        if !toolbarDimmed { toolbarDimmed = true }
    }

    /// Height of the software keyboard over the bottom of the screen (0 when floating or hidden).
    private var keyboardObstruction: CGFloat {
        guard let kb = keyboardFrame, let view = screen.view, let window = view.window else { return 0 }
        let frame = window.screen.coordinateSpace.convert(kb, to: view)
        return max(0, ImeLift.bottomOcclusion(keyboard: frame, bounds: view.bounds) - view.safeAreaInsets.bottom)
    }

    private func isKeyboardNotificationForScreen(_ note: Notification) -> Bool {
        // From iOS 16.1 onwards the notification object identifies the keyboard's screen.
        guard let kbScreen = note.object as? UIScreen else { return true }
        return kbScreen === screen.view?.window?.screen
    }
}
