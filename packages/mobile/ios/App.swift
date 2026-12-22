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
    private let controller = HyperChadViewController()

    func scene(_ scene: UIScene, willConnectTo _: UISceneSession, options: UIScene.ConnectionOptions) {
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
        options.urlContexts.first.map { open($0.url) }
    }

    func scene(_: UIScene, openURLContexts contexts: Set<UIOpenURLContext>) {
        contexts.first.map { open($0.url) }
    }

    /// Goes to the page a `wwmtf://` link names: the browser hands a Google
    /// sign-in started here back as `wwmtf://auth/google/callback?…`, and the
    /// app finishes it with the sign-in cookie only it holds.
    private func open(_ url: URL) {
        guard url.scheme == "wwmtf", url.host == "auth",
              let components = URLComponents(url: url, resolvingAgainstBaseURL: false)
        else { return }
        let path = "/auth" + components.percentEncodedPath
        let page = components.percentEncodedQuery.map { "\(path)?\($0)" } ?? path
        controller.hyperChad.send(.open(url: page))
    }
}
