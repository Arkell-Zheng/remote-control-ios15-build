import Foundation

/// Built-in EasyTier room configuration (`rcet1:<base64url JSON>`).
struct EasyTierRoom: Codable, Equatable {
    var name: String
    var secret: String
    var peers: [String]

    enum CodingKeys: String, CodingKey {
        case name = "n"
        case secret = "s"
        case peers = "p"
    }

    init(name: String, secret: String, peers: [String]) {
        self.name = name
        self.secret = secret
        self.peers = peers
    }
}

struct EasyTierPublicPeer: Identifiable, Equatable {
    let zh: String
    let en: String
    let url: String

    var id: String { url }

    func label(isEnglish: Bool) -> String {
        isEnglish ? en : zh
    }

    static let presets: [EasyTierPublicPeer] = [
        EasyTierPublicPeer(zh: "浙江电信", en: "ZJ Telecom", url: "tcp://ros.scpsl.com.cn:11010"),
        EasyTierPublicPeer(zh: "张家口", en: "Zhangjiakou", url: "tcp://boi.de5.net:11010"),
        EasyTierPublicPeer(zh: "厦门唯爱", en: "Xiamen", url: "tcp://easytier.weiai.org.cn:11010"),
        EasyTierPublicPeer(zh: "海波", en: "Haibo", url: "tcp://225284.xyz:11010"),
    ]

    static let defaultURLs: [String] = presets.map(\.url)
}

enum EasyTierRoomCodec {
    static let prefix = "rcet1:"
    static let maxCodeLength = 512

    /// Accepts a bare `rcet1:<base64url>` room code candidate for QR scanning.
    static func roomCodeCandidate(_ raw: String) -> String? {
        let code = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard code.hasPrefix(prefix), code.utf8.count <= maxCodeLength else { return nil }
        let body = code.utf8.dropFirst(prefix.utf8.count)
        guard !body.isEmpty else { return nil }
        for byte in body {
            let ok = (byte >= 65 && byte <= 90)   // A-Z
                || (byte >= 97 && byte <= 122)    // a-z
                || (byte >= 48 && byte <= 57)     // 0-9
                || byte == 45                     // -
                || byte == 95                     // _
            if !ok { return nil }
        }
        return code
    }

    /// Validates a peer URL against the same rules as Rust `easytier_plugin::decode_room`.
    static func isValidPeerURL(_ raw: String) -> Bool {
        let peer = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard peer == raw, !peer.isEmpty else { return false }
        guard !peer.contains(where: \.isWhitespace) else { return false }
        guard let schemeRange = peer.range(of: "://") else { return false }
        let scheme = String(peer[..<schemeRange.lowerBound])
        let allowPath: Bool
        switch scheme {
        case "tcp", "udp", "wg", "quic": allowPath = false
        case "ws", "wss": allowPath = true
        default: return false
        }
        let rest = peer[schemeRange.upperBound...]
        if rest.contains(where: { $0 == "?" || $0 == "#" || $0 == "@" }) {
            return false
        }
        let authority: Substring
        if let slash = rest.firstIndex(of: "/") {
            guard allowPath else { return false }
            authority = rest[..<slash]
        } else {
            authority = rest
        }
        guard let colon = authority.lastIndex(of: ":") else { return false }
        let host = authority[..<colon]
        let portStr = authority[authority.index(after: colon)...]
        guard !host.isEmpty,
              !portStr.isEmpty,
              portStr.utf8.allSatisfy({ $0 >= 48 && $0 <= 57 }),
              let port = UInt16(portStr),
              port != 0 else {
            return false
        }
        if host.hasPrefix("[") {
            guard host.hasSuffix("]") else { return false }
            let inner = String(host.dropFirst().dropLast())
            var addr = in6_addr()
            return inner.withCString { inet_pton(AF_INET6, $0, &addr) == 1 }
        }
        return !host.contains(where: { $0 == ":" || $0 == "[" || $0 == "]" })
    }

    /// Trims and deduplicates peer URLs while preserving order.
    static func normalizedPeers(_ raw: [String]) -> [String] {
        var seen = Set<String>()
        var result: [String] = []
        for item in raw {
            let trimmed = item.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty, seen.insert(trimmed).inserted else { continue }
            result.append(trimmed)
        }
        return result
    }

    /// Encodes a validated room into canonical unpadded `rcet1:` base64url form.
    static func encode(_ room: EasyTierRoom) -> String? {
        let name = room.name.trimmingCharacters(in: .whitespacesAndNewlines)
        let peers = normalizedPeers(room.peers)
        guard !name.isEmpty, !room.secret.isEmpty, !peers.isEmpty else { return nil }
        guard peers.allSatisfy(isValidPeerURL) else { return nil }
        let clean = EasyTierRoom(name: name, secret: room.secret, peers: peers)
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.withoutEscapingSlashes]
        guard let data = try? encoder.encode(clean) else { return nil }
        let b64 = data.base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
        let code = prefix + b64
        guard code.utf8.count <= maxCodeLength else { return nil }
        return code
    }

    /// Decodes a canonical unpadded `rcet1:` room code with strict validation.
    static func decode(_ raw: String) -> EasyTierRoom? {
        guard let code = roomCodeCandidate(raw) else { return nil }
        let body = code.utf8.dropFirst(prefix.utf8.count)
        var bits: UInt8 = 0
        var acc: UInt16 = 0
        var bytes: [UInt8] = []
        bytes.reserveCapacity(body.count * 3 / 4)
        for byte in body {
            let val: UInt8
            switch byte {
            case 65...90: val = byte - 65
            case 97...122: val = byte - 97 + 26
            case 48...57: val = byte - 48 + 52
            case 45: val = 62
            case 95: val = 63
            default: return nil
            }
            acc = (acc << 6) | UInt16(val)
            bits += 6
            if bits >= 8 {
                bits -= 8
                bytes.append(UInt8((acc >> bits) & 0xFF))
                acc &= (1 << bits) - 1
            }
        }
        guard bits < 6, acc == 0 else { return nil }
        guard let room = try? JSONDecoder().decode(EasyTierRoom.self, from: Data(bytes)) else {
            return nil
        }
        guard !room.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              !room.secret.isEmpty,
              !room.peers.isEmpty,
              room.peers.allSatisfy(isValidPeerURL) else {
            return nil
        }
        return room
    }
}
