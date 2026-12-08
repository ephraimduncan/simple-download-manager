import Foundation
import SafariServices

/// Safari Web Extension native messaging bridge.
/// Forwards SFExtensionMessageKey JSON payloads from the WebExtension background page
/// to the running Simple Download Manager app over its Unix domain socket (4-byte LE framing).
final class SafariWebExtensionHandler: NSObject, NSExtensionRequestHandling {
    private static let socketRelPath = "Library/Application Support/Simple Download Manager/ipc.sock"

    func beginRequest(with context: NSExtensionContext) {
        let request = context.inputItems.first as? NSExtensionItem
        let message = request?.userInfo?[SFExtensionMessageKey] ?? [:]

        let reply: [String: Any]
        do {
            let payload = try JSONSerialization.data(withJSONObject: message, options: [])
            let responseData = try Self.roundTrip(payload: payload)
            if let decoded = try JSONSerialization.jsonObject(with: responseData) as? [String: Any] {
                reply = decoded
            } else {
                reply = ["type": "error", "code": "invalid_json", "message": "Non-object response from Simple Download Manager"]
            }
        } catch {
            reply = [
                "type": "error",
                "code": "app_unavailable",
                "message": "Could not reach Simple Download Manager: \(error.localizedDescription)"
            ]
        }

        let response = NSExtensionItem()
        response.userInfo = [SFExtensionMessageKey: reply]
        context.completeRequest(returningItems: [response], completionHandler: nil)
    }

    private static func roundTrip(payload: Data) throws -> Data {
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        let socketPath = (home as NSString).appendingPathComponent(socketRelPath)

        let fd = socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else {
            throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno))
        }
        defer { close(fd) }

        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        let pathBytes = socketPath.utf8CString
        guard pathBytes.count <= MemoryLayout.size(ofValue: addr.sun_path) else {
            throw NSError(domain: "com.ephraimduncan.simpledownloadmanager.safari", code: 1, userInfo: [NSLocalizedDescriptionKey: "Socket path too long"])
        }
        withUnsafeMutableBytes(of: &addr.sun_path) { buf in
            for (i, b) in pathBytes.enumerated() {
                buf[i] = UInt8(bitPattern: b)
            }
        }

        let addrLen = socklen_t(MemoryLayout<sockaddr_un>.size)
        let rc = withUnsafePointer(to: &addr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                connect(fd, $0, addrLen)
            }
        }
        guard rc == 0 else {
            throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno))
        }

        var lenLE = UInt32(payload.count).littleEndian
        var framed = Data(bytes: &lenLE, count: 4)
        framed.append(payload)
        try writeAll(fd: fd, data: framed)

        let header = try readExact(fd: fd, count: 4)
        let respLen = header.withUnsafeBytes { $0.load(as: UInt32.self).littleEndian }
        guard respLen > 0 && respLen <= 4 * 1024 * 1024 else {
            throw NSError(domain: "com.ephraimduncan.simpledownloadmanager.safari", code: 2, userInfo: [NSLocalizedDescriptionKey: "Invalid response length"])
        }
        return try readExact(fd: fd, count: Int(respLen))
    }

    private static func writeAll(fd: Int32, data: Data) throws {
        try data.withUnsafeBytes { raw in
            guard let base = raw.baseAddress else { return }
            var sent = 0
            while sent < data.count {
                let n = write(fd, base.advanced(by: sent), data.count - sent)
                if n <= 0 { throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno)) }
                sent += n
            }
        }
    }

    private static func readExact(fd: Int32, count: Int) throws -> Data {
        var out = Data(count: count)
        try out.withUnsafeMutableBytes { raw in
            guard let base = raw.baseAddress else { return }
            var got = 0
            while got < count {
                let n = read(fd, base.advanced(by: got), count - got)
                if n <= 0 { throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno)) }
                got += n
            }
        }
        return out
    }
}
