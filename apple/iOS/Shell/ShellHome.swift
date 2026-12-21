import SwiftUI

struct BasaMark: View {
    let size: CGFloat
    var body: some View {
        Image("BasaMark")
            .resizable()
            .frame(width: size, height: size)
            .clipShape(RoundedRectangle(cornerRadius: size * 0.23, style: .continuous))
            .accessibilityHidden(true)
    }
}

struct ShellHome: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        ScrollView {
            if workspace.pages.isEmpty {
                VStack(alignment: .leading, spacing: 0) {
                    BasaMark(size: 54)
                    Text("Welcome to Basa").font(.largeTitle.bold()).padding(.top, 16)
                        .accessibilityAddTraits(.isHeader)
                    Text("Your pages live on this iPhone. You can read and edit them offline.")
                        .foregroundStyle(.secondary).lineSpacing(3).padding(.top, 10)
                    Button {
                        Feedback.selection()
                        workspace.newPage()
                    } label: {
                        Label("Create a page", systemImage: "square.and.pencil")
                            .font(.headline).frame(maxWidth: .infinity, minHeight: 44)
                            .foregroundStyle(Color(uiColor: .systemBackground))
                    }
                    .buttonStyle(.glassProminent).accessibilityIdentifier("home.newPage")
                    .padding(.top, 24).padding(.bottom, 16)
                    VStack(alignment: .leading, spacing: 4) {
                        starterLink
                        todayLink
                        if workspace.sync.configuration == nil {
                            Button {
                                Feedback.selection()
                                workspace.showSettings = true
                            } label: {
                                action("Connect to a hub", subtitle: "Sync an existing vault", icon: "arrow.triangle.2.circlepath", color: .teal)
                            }.accessibilityIdentifier("home.connect")
                        }
                    }
                }
                .padding(.horizontal, 20).padding(.top, 16).padding(.bottom, 32).frame(maxWidth: 530)
                .frame(maxWidth: .infinity)
            } else {
                LazyVStack(alignment: .leading, spacing: 0) {
                    TimelineView(.periodic(from: Calendar.current.startOfDay(for: .now), by: 3600)) { context in
                        Text(context.date, format: .dateTime.weekday(.wide).month(.wide).day())
                            .font(.title2.bold()).accessibilityAddTraits(.isHeader)
                    }
                    .padding(.top, 10)
                    .padding(.bottom, 12)

                    todayLink
                        .padding(.horizontal, 12)
                        .background(
                            RoundedRectangle(cornerRadius: 14, style: .continuous)
                                .fill(Color.primary.opacity(colorScheme == .dark ? 0.06 : 0.035))
                        )

                    let favorites = workspace.pages.ordered(by: workspace.favorites)
                    let pinned = Set(workspace.favorites)
                    let recent = Array(workspace.pages.ordered(by: workspace.recent.filter { !pinned.contains($0) }).prefix(6))
                    if !favorites.isEmpty {
                        ShellHeading("Favorites")
                        pageSection(favorites, prefix: "home.favorite")
                    }
                    if !recent.isEmpty {
                        ShellHeading("Recently opened")
                        pageSection(recent, prefix: "home.recent")
                    }
                    let shown = pinned.union(recent.map(\.id))
                    let other = workspace.pages.filter { $0.parentId == nil && !shown.contains($0.id) }
                    if !other.isEmpty {
                        ShellHeading(shown.isEmpty ? "Top-level pages" : "Other pages")
                        pageSection(other, prefix: "home.page")
                    }

                    Rectangle()
                        .fill(Color.primary.opacity(colorScheme == .dark ? 0.09 : 0.06))
                        .frame(height: 0.5)
                        .padding(.top, 22)
                        .padding(.bottom, 6)
                    starterLink
                }
                .padding(.horizontal, 20)
                .padding(.bottom, 32)
            }
        }
        .scrollEdgeEffectStyle(.soft, for: .all)
        .buttonStyle(.plain)
    }

    private func pageSection(_ pages: [FfiPageNode], prefix: String) -> some View {
        ForEach(pages, id: \.id) { page in
            ShellPageLink(page: page, prefix: prefix)
        }
    }

    private var starterLink: some View {
        Button {
            Feedback.selection()
            workspace.go(.templates)
        } label: {
            action("Browse starters", subtitle: "Try a journal, budget or planner", icon: "rectangle.stack", color: .indigo)
        }.accessibilityIdentifier("home.templates")
    }

    private var todayLink: some View {
        Button {
            Feedback.selection()
            workspace.today()
        } label: {
            action("Today’s note", subtitle: "Open your daily journal", icon: "calendar", color: .red)
        }.accessibilityIdentifier("home.today")
    }

    private func action(_ title: String, subtitle: String, icon: String, color: Color) -> some View {
        HStack(spacing: 12) {
            Image(systemName: icon)
                .fontWeight(.regular)
                .foregroundStyle(color.opacity(0.9))
                .font(.title3)
                .frame(width: 28)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.body.weight(.medium))
                Text(subtitle).font(.subheadline).foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
            Image(systemName: "chevron.forward").font(.caption2.weight(.semibold)).foregroundStyle(.tertiary)
        }.padding(.vertical, 12).contentShape(Rectangle())
    }
}

struct ShellHeading: View {
    let title: String
    init(_ title: String) { self.title = title }
    var body: some View {
        Text(title).font(.footnote.weight(.semibold)).foregroundStyle(.secondary)
            .accessibilityAddTraits(.isHeader)
            .padding(.top, 24).padding(.bottom, 6)
    }
}

struct ShellPageLink: View {
    @Environment(Workspace.self) private var workspace
    let page: FfiPageNode
    let prefix: String
    var body: some View {
        Button {
            Feedback.selection()
            workspace.open(page.id)
        } label: {
            HStack(spacing: 12) {
                PageMark(icon: page.icon, kind: page.kind, isFolder: page.isFolder)
                Text(page.title).lineLimit(2)
                Spacer(minLength: 0)
            }.frame(maxWidth: .infinity, minHeight: 46, alignment: .leading).contentShape(Rectangle())
        }.accessibilityIdentifier("\(prefix).\(page.id)")
    }
}
