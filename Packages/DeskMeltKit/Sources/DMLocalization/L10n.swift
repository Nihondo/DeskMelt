import Foundation

/// Shared UI translations. Language selection follows the app's preferred languages in the OS settings.
public enum L10n {
    /// Localizes a complete sentence while preserving typed interpolation and plural rules.
    /// `language` is for previews and tests; normal app code uses the OS-selected language.
    public static func text(_ value: String.LocalizationValue, language: String? = nil) -> String {
        String(localized: value, bundle: bundle(for: language), locale: Locale(identifier: preferredLanguage(language)))
    }

    /// Localizes existing printf-based statistics. Keep argument types identical in every translation.
    public static func format(_ key: String, _ arguments: CVarArg..., language: String? = nil) -> String {
        let template = bundle(for: language).localizedString(forKey: key, value: nil, table: nil)
        return String(format: template, arguments: arguments)
    }

    static func bundle(for language: String?) -> Bundle {
        guard let language else { return .module }
        let match = preferredLanguage(language)
        guard let path = Bundle.module.path(forResource: match, ofType: "lproj"),
              let bundle = Bundle(path: path) else { return .module }
        return bundle
    }

    private static func preferredLanguage(_ language: String?) -> String {
        guard let language else { return Bundle.module.preferredLocalizations.first ?? "en" }
        return Bundle.preferredLocalizations(from: Bundle.module.localizations,
                                              forPreferences: [language, "en"]).first ?? "en"
    }
}
