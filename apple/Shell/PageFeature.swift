import Foundation

/// One feature of the hosted page view: it is built with the page host it serves and registers the bridge
/// messages it answers. Each feature owns its own file; `PageHost` builds the list once.
@MainActor
protocol BridgeFeature: AnyObject {
    init(host: PageHost)
    func register(with router: BridgeRouter)
    /// Sent to the editor after every load of its web view, once the first page is on its way.
    var messagesOnLoad: [HostMessage] { get }
}

extension BridgeFeature {
    func register(with router: BridgeRouter) {}
    var messagesOnLoad: [HostMessage] { [] }
}
