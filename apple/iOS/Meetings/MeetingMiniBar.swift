import SwiftUI

/// The meeting that goes on while its screen is closed. Takes no room when there is none.
struct MeetingMiniBar: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var session: MeetingSession { workspace.meetings }

    var body: some View {
        let shown = session.isActive && !workspace.showMeeting
        VStack(spacing: 0) {
            if shown { bar.transition(reduceMotion ? .opacity : .opacity.combined(with: .offset(y: 12))) }
        }
        .animation(reduceMotion ? .easeOut(duration: 0.14) : .snappy(duration: 0.28), value: shown)
    }

    private var bar: some View {
        HStack(spacing: 4) {
            Button { workspace.showMeeting = true } label: {
                HStack(spacing: 12) {
                    mark.frame(width: 40, height: 28)
                    Text(title).font(.subheadline.weight(.semibold)).lineLimit(1)
                    Spacer(minLength: 0)
                    if session.isRecording {
                        Text(meetingClock(session.seconds)).font(.subheadline.monospacedDigit())
                            .foregroundStyle(.secondary)
                    }
                }
                .frame(minHeight: 48).contentShape(Rectangle())
            }
            .accessibilityElement(children: .combine).accessibilityHint("Opens the meeting")
            .accessibilityIdentifier("meeting.minibar")
            if session.isRecording {
                let resumes = session.paused && session.agreed
                // Without everyone's agreement the way to continue is on the meeting's own screen.
                Button(!session.paused ? "Pause recording" : resumes ? "Resume recording" : "Open the meeting to resume",
                       systemImage: session.paused ? "play.fill" : "pause.fill") {
                    if !session.paused || resumes { session.togglePause() } else { workspace.showMeeting = true }
                }
                .labelStyle(.iconOnly).frame(width: 44, height: 48).contentShape(Rectangle())
                .accessibilityIdentifier("meeting.minibar.pause")
            }
        }
        .buttonStyle(.plain).dynamicTypeSize(...DynamicTypeSize.xxxLarge)
        .padding(.leading, 14).padding(.trailing, session.isRecording ? 4 : 16)
        .glassEffect(.regular.interactive(), in: .capsule)
        .frame(maxWidth: 384)
        .padding(.horizontal, 20).padding(.vertical, 4)
        .frame(maxWidth: .infinity)
    }

    @ViewBuilder private var mark: some View {
        switch session.phase {
        case .recording: MeetingWave(meter: session.meter, paused: session.paused, compact: true)
        case .transcribing: ActivityMark(.listening)
        case .summarizing: ActivityMark(.writing)
        case .stuck: Image(systemName: "exclamationmark.circle").foregroundStyle(.orange)
        case .review, .setup: Image(systemName: "checkmark.circle").foregroundStyle(.tint)
        }
    }

    private var title: String {
        switch session.phase {
        case .recording: session.paused ? String(localized: "Paused") : String(localized: "Recording")
        case let .transcribing(fraction):
            String(localized: "Turning speech into text, \(Int(min(1, max(0, fraction)) * 100))%")
        case .summarizing: String(localized: "Writing the summary")
        case .review, .setup: String(localized: "Meeting note ready to review")
        case .stuck: String(localized: "Meeting needs attention")
        }
    }
}
