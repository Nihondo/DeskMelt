import Testing
@testable import DMTheme

struct BrandAppIconTests {
    /// The About page showed a blank where the icon belongs because the PNG was looked up as an asset catalog name.
    @Test func theIconPictureCanBeReadFromTheResourceBundle() throws {
        let picture = try #require(BrandAppIcon.picture)
        #expect(picture.width == 512 && picture.height == 512)
    }
}
