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

    func testFetchResultSkipsNullListings() throws {
        let json = """
        {
          "result": [
            null,
            {
              "id": "abc123",
              "item": {"name": "Test Item", "typeLine": "Quarterstaff"},
              "listing": {"price": {"amount": 5, "currency": "chaos"}, "whisper": "hi"}
            },
            null
          ]
        }
        """
        let decoded = try JSONDecoder().decode(TradeFetchResult.self, from: Data(json.utf8))

        XCTAssertEqual(decoded.result.count, 1)
        XCTAssertEqual(decoded.result.first?.id, "abc123")
        XCTAssertEqual(decoded.result.first?.listing.price?.currency, "chaos")
    }

    func testSnapshotPairDerivationMath() {
        let refs = [
            Poe2ScoutReferenceCurrency(apiId: "exalted", relativePrice: 1.0),
            Poe2ScoutReferenceCurrency(apiId: "chaos", relativePrice: 3.0),
            Poe2ScoutReferenceCurrency(apiId: "divine", relativePrice: 30.0),
        ]
        let pairs = Poe2ScoutClient.buildSnapshotPairs(from: refs)

        XCTAssertEqual(pairs["divine->chaos"] ?? 0, 10.0, accuracy: 0.01)  // 30/3 = 10
        XCTAssertEqual(pairs["chaos->divine"] ?? 0, 0.1, accuracy: 0.01)   // 3/30 = 0.1
        XCTAssertEqual(pairs["exalted->chaos"] ?? 0, 1.0 / 3.0, accuracy: 0.01)
        XCTAssertEqual(pairs["chaos->exalted"] ?? 0, 3.0, accuracy: 0.01)
        XCTAssertEqual(pairs["divine->exalted"] ?? 0, 30.0, accuracy: 0.01)
        XCTAssertEqual(pairs["exalted->divine"] ?? 0, 1.0 / 30.0, accuracy: 0.01)

        // No self-pairs
        XCTAssertNil(pairs["divine->divine"])
        XCTAssertNil(pairs["chaos->chaos"])
    }
}
