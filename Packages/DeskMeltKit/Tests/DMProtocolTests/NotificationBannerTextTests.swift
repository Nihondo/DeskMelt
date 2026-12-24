import Testing
@testable import DMProtocol

@Suite struct NotificationBannerTextTests {
    @Test func japaneseDescriptionWithSubtitle() {
        let text = NotificationBannerText(
            description: "スクリプトエディタ、タイトルです, サブ, ボディのテキスト",
            texts: ["title": "タイトルです", "subtitle": "サブ", "body": "ボディのテキスト"])
        #expect(text.appName == "スクリプトエディタ")
        #expect(text.title == "タイトルです")
        #expect(text.body == "サブ\nボディのテキスト")
    }

    @Test func englishDescription() {
        let text = NotificationBannerText(description: "Messages, Alice, Lunch at noon?",
                                          texts: ["title": "Alice", "body": "Lunch at noon?"])
        #expect(text.appName == "Messages")
        #expect(text.title == "Alice")
        #expect(text.body == "Lunch at noon?")
    }

    @Test func bodyWithoutTitle() {
        let text = NotificationBannerText(description: "ビルド、完了しました", texts: ["body": "完了しました"])
        #expect(text.appName == "ビルド")
        #expect(text.title.isEmpty)
        #expect(text.body == "完了しました")
    }

    @Test func appNameThatContainsTheTitle() {
        let text = NotificationBannerText(description: "T、T, one", texts: ["title": "T", "body": "one"])
        #expect(text.appName == "T")
    }

    @Test func descriptionWithoutChildren() {
        let text = NotificationBannerText(description: "Mail、Subject, Body", texts: [:])
        #expect(text.appName == "Mail")
        #expect(text.title == "Subject, Body")
        #expect(text.body.isEmpty)
    }

    @Test func recognizesOwnApps() {
        let mirrored = NotificationBannerText(description: "DeskMelt、バックアップが完了しました, Sample Timer — local-mac, 保存しました",
                                              texts: ["title": "バックアップが完了しました",
                                                      "subtitle": "Sample Timer — local-mac", "body": "保存しました"])
        #expect(mirrored.appName == "DeskMelt")
        #expect(mirrored.isFromOwnApp)
        #expect(NotificationBannerText(description: "deskmelt server, T, B", texts: ["title": "T", "body": "B"]).isFromOwnApp)
        #expect(!NotificationBannerText(description: "Teams, T, B", texts: ["title": "T", "body": "B"]).isFromOwnApp)
        #expect(!NotificationBannerText(description: "DeskMelt Notes, T, B", texts: ["title": "T", "body": "B"]).isFromOwnApp)
        #expect(!NotificationBannerText(description: nil, texts: [:]).isFromOwnApp)
    }

    @Test func nothingToRead() {
        let text = NotificationBannerText(description: nil, texts: [:])
        #expect(text.appName.isEmpty && text.title.isEmpty && text.body.isEmpty)
    }
}
