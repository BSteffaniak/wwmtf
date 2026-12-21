import UIKit

/// Words with More Than Friends on iOS: the wwmtf server's pages shown with
/// HyperChad's UIKit toolkit (the Rust side is `packages/mobile`).
@main
final class AppDelegate: UIResponder, UIApplicationDelegate {
    func application(
        _: UIApplication,
        configurationForConnecting session: UISceneSession,
        options _: UIScene.ConnectionOptions
    ) -> UISceneConfiguration {
        let configuration = UISceneConfiguration(name: nil, sessionRole: session.role)
        configuration.delegateClass = SceneDelegate.self
        return configuration
    }
}

final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private let controller = GameViewController()

    func scene(_ scene: UIScene, willConnectTo _: UISceneSession, options _: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        window.rootViewController = controller
        window.makeKeyAndVisible()
        self.window = window
        controller.hyperChad.onTitle = { scene.title = $0 ?? "Words with More Than Friends" }
        #if DEBUG
        // Scripts drive debug builds on a simulator (HyperChad's `drive.sh`).
        controller.hyperChad.listenForAutomation("com.wwmtf.ios")
        #endif
    }
}

final class GameViewController: UIViewController {
    let hyperChad = HyperChadView()

    override func loadView() {
        view = hyperChad
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        hyperChad.start()
    }
}
