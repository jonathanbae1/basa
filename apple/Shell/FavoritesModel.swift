import Observation

// New in Basa: the favorite pages in favorite order, read through `VaultStore.favorites()`. Home shows them
// as cards and the sidebar as its Favorites section; both read this one list, which reloads on every change batch.

@MainActor @Observable
final class FavoritesModel {
    @ObservationIgnored private let store: any VaultStore

    /// In favorite order.
    private(set) var pages: [PageRef] = []
    private(set) var errorMessage: String?

    @ObservationIgnored private var loadGeneration = 0

    init(store: any VaultStore) {
        self.store = store
    }

    func contains(_ id: PageID) -> Bool { pages.contains { $0.id == id } }

    func reload() async {
        loadGeneration += 1
        let generation = loadGeneration
        do {
            let read = try await store.favorites()
            guard generation == loadGeneration else { return }
            pages = read
            errorMessage = nil
        } catch {
            guard generation == loadGeneration else { return }
            errorMessage = error.localizedDescription
        }
    }
}
