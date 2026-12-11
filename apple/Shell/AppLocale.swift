import Foundation

/// The locale the shell writes dates, times and relative times in: the language the app is shown in, so a date never
/// mixes one language with the format of another. English keeps the United States format the shell has always used,
/// whatever region the Mac is set to.
enum AppLocale {
    static var current: Locale {
        Locale(identifier: Bundle.main.preferredLocalizations.first == "ko" ? "ko_KR" : "en_US")
    }
}
