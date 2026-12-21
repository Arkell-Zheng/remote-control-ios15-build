import GameController
import UIKit

/// 使用真正的全屏呈现控制器向 UIKit 请求锁定；透明背景保留下方的视频与缩放。
/// 覆盖层接管 UIKit 指针事件，避免同一次移动或按键再经过绝对坐标路径。
final class MouseLockController: UIViewController {
    weak var screen: RemoteScreenView?
    private let mouse: GCMouse
    private let automatic: Bool
    private var capture: RelativeMouseInput?
    private var requesting = true
    private var timeout: DispatchWorkItem?
    private let isCurrentSession: () -> Bool
    var didFinish: (_ userInitiated: Bool) -> Void = { _ in }

    init(
        screen: RemoteScreenView,
        mouse: GCMouse,
        automatic: Bool = false,
        isCurrentSession: @escaping () -> Bool
    ) {
        self.screen = screen
        self.mouse = mouse
        self.automatic = automatic
        self.isCurrentSession = isCurrentSession
        super.init(nibName: nil, bundle: nil)
        modalPresentationStyle = .overFullScreen
        modalTransitionStyle = .crossDissolve
        isModalInPresentation = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }
    override var prefersPointerLocked: Bool { requesting }
    override var prefersStatusBarHidden: Bool { true }
    override var prefersHomeIndicatorAutoHidden: Bool { true }
    override var canBecomeFirstResponder: Bool { true }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .clear
        let exit = UIButton(type: .system)
        var config = UIButton.Configuration.filled()
        config.title = screen?.mouseLockText("解锁鼠标", "Unlock Mouse")
        config.image = UIImage(systemName: "lock.open")
        config.imagePadding = 6
        config.cornerStyle = .capsule
        exit.configuration = config
        exit.translatesAutoresizingMaskIntoConstraints = false
        exit.addTarget(self, action: #selector(stopByUser), for: .touchUpInside)
        view.addSubview(exit)
        NSLayoutConstraint.activate([
            exit.centerXAnchor.constraint(equalTo: view.safeAreaLayoutGuide.centerXAnchor),
            exit.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 8),
            exit.heightAnchor.constraint(greaterThanOrEqualToConstant: 44)
        ])
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(lockChanged), name: UIPointerLockState.didChangeNotification, object: nil)
        center.addObserver(self, selector: #selector(stopBySystem), name: UIApplication.willResignActiveNotification, object: nil)
        center.addObserver(self, selector: #selector(stopBySystem), name: .GCMouseDidDisconnect, object: mouse)
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        guard requesting else { return }
        becomeFirstResponder()
        setNeedsUpdateOfPrefersPointerLocked()
        lockChanged()
        guard capture == nil, requesting else { return }
        let work = DispatchWorkItem { [weak self] in
            guard let self, self.capture == nil else { return }
            if !self.automatic {
                self.screen?.reportLockUnavailable()
            }
            self.stop(userInitiated: self.automatic)
        }
        timeout = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.5, execute: work)
    }

    private var maySend: Bool {
        requesting && isCurrentSession() && screen?.canCaptureMouse == true &&
            view.window?.windowScene?.pointerLockState?.isLocked == true
    }

    @objc private func lockChanged() {
        guard requesting, viewIfLoaded?.window != nil else { return }
        if maySend {
            if capture == nil {
                capture = RelativeMouseInput(mouse: mouse, onInteraction: { [weak screen] in
                    screen?.noteLockedMouseInteraction()
                }) { [weak self] in self?.maySend == true }
                if capture != nil { timeout?.cancel() }
            }
        } else if capture != nil {
            let userReleased = isCurrentSession() && screen?.canCaptureMouse == true
            stop(userInitiated: userReleased)
        }
    }

    @objc private func stopByUser() {
        stop(userInitiated: true)
    }

    @objc private func stopBySystem() {
        stop(userInitiated: false)
    }

    func stop(userInitiated: Bool = false) {
        guard requesting else { return }
        finishCapture(userInitiated: userInitiated)
        dismiss(animated: false) { [weak screen] in
            guard screen?.canCaptureMouse == true else { return }
            _ = screen?.becomeFirstResponder()
        }
    }

    private func finishCapture(userInitiated: Bool) {
        guard requesting else { return }
        requesting = false
        timeout?.cancel()
        NotificationCenter.default.removeObserver(self)
        capture?.stop(releaseButtons: isCurrentSession())
        capture = nil
        setNeedsUpdateOfPrefersPointerLocked()
        didFinish(userInitiated)
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        finishCapture(userInitiated: false)
    }

    // Esc 留在本地用于解锁，其余键沿用普通会话的扫描码、组合键和连发逻辑。
    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if presses.contains(where: { $0.key?.keyCode == .keyboardEscape }) { stop(userInitiated: true); return }
        if maySend { screen?.pressesBegan(presses, with: event) }
    }
    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if maySend { screen?.pressesEnded(presses, with: event) }
    }
    override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if maySend { screen?.pressesCancelled(presses, with: event) }
    }
}
