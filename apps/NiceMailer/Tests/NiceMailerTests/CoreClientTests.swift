import Foundation
import Testing
@testable import NiceMailer

/// How a line of the core is read (`CoreClient.result`).
struct CoreClientTests {
    private func read(_ line: String) -> String? {
        CoreClient.result(in: Data(line.utf8)).map { "\($0.id) \(String(decoding: $0.json, as: UTF8.self))" }
    }

    /// The result of a response is cut out as it is written, whatever its
    /// type and what its texts hold.
    @Test func theResultIsCutOutOfTheLine() {
        #expect(read(#"{"jsonrpc":"2.0","id":7,"result":{"items":[],"next_cursor":null}}"#) == #"7 {"items":[],"next_cursor":null}"#)
        #expect(read(#"{"jsonrpc":"2.0","id":120,"result":"pong"}"#) == #"120 "pong""#)
        #expect(read(#"{"jsonrpc":"2.0","id":1,"result":null}"#) == "1 null")
        #expect(read(#"{"jsonrpc":"2.0","id":1,"result":{"subject":"},\"result\":{ é"}}"#) == #"1 {"subject":"},\"result\":{ é"}"#)
    }

    /// Anything else is left to the reading of the whole line.
    @Test func theOtherLinesTakeTheLongWay() {
        #expect(read(#"{"jsonrpc":"2.0","id":7,"error":{"code":1000,"message":"no"}}"#) == nil)
        #expect(read(#"{"jsonrpc":"2.0","id":null,"error":{"code":1003,"message":"no"}}"#) == nil)
        #expect(read(#"{"jsonrpc":"2.0","method":"FolderChanged","params":{"id":3}}"#) == nil)
        #expect(read(#"{"id":7,"jsonrpc":"2.0","result":{}}"#) == nil)
        #expect(read(#"{"jsonrpc":"2.0","id":"a","result":{}}"#) == nil)
        #expect(read("") == nil)
        #expect(read("not json") == nil)
    }
}
