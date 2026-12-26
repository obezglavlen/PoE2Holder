import XCTest
@testable import Poe2Holder

final class TradeClientEncodingTests: XCTestCase {
    func testEncodeQueryValueEscapesBase64Characters() {
        XCTAssertEqual(TradeClient.encodeQueryValue("abc+def/ghi=="), "abc%2Bdef%2Fghi%3D%3D")
    }

    func testFetchURLEncodesSearchIDAndIncludesRealm() {
        let url = TradeClient.fetchURL(ids: ["a", "b"], searchId: "H4sI+abc/def=")

        XCTAssertTrue(url.contains("query=H4sI%2Babc%2Fdef%3D"))
        XCTAssertTrue(url.contains("&realm=poe2"))
        XCTAssertFalse(url.contains("+"))
    }

    func testEncodePathComponentEscapesSpaces() {
        XCTAssertEqual(TradeClient.encodePathComponent("Conquerors of Wraeclast"), "Conquerors%20of%20Wraeclast")
    }
}
