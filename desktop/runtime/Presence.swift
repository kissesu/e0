import CryptoKit
import Foundation
import LocalAuthentication
import Security

// 辅助程序只处理密钥引用和签名。命令行、标准错误和文件名均不包含恢复码。
struct Request: Decodable {
    var operation: String
    var directory: String?
    var publicKey: String?
    var payload: String?
    var action: String?
    var proposal: String?
}

enum Failure: Error { case unavailable, invalid, key, denied }
typealias SigningKey = SecureEnclave.P256.Signing.PrivateKey

func reference(_ root: URL, _ key: Data) -> URL {
    root.appendingPathComponent(SHA256.hash(data: key).map { String(format: "%02x", $0) }.joined() + ".se")
}

func run(_ request: Request) throws -> [String:String] {
    let auth = LAContext()
    defer { auth.invalidate() }
    auth.touchIDAuthenticationAllowableReuseDuration = 0
    auth.localizedFallbackTitle = "使用登录密码"
    auth.localizedCancelTitle = "取消"
    let hasTouch = auth.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil) && auth.biometryType == .touchID
    if request.operation == "check" {
        return ["enclave":SecureEnclave.isAvailable ? "yes" : "no", "biometry":hasTouch ? "Touch ID" : "密码",
                "owner":auth.canEvaluatePolicy(.deviceOwnerAuthentication, error: nil) ? "yes" : "no"]
    }
    guard SecureEnclave.isAvailable, let dir = request.directory, dir.hasPrefix("/") else { throw Failure.unavailable }
    let root = URL(fileURLWithPath: dir, isDirectory: true)
    let files = FileManager.default
    try files.createDirectory(at:root, withIntermediateDirectories:true,attributes:[.posixPermissions:0o700])
    guard try root.resourceValues(forKeys:[.isSymbolicLinkKey]).isSymbolicLink != true else { throw Failure.invalid }
    if request.operation == "generate" {
        guard let acl = SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
                                                        [.privateKeyUsage, .userPresence], nil) else { throw Failure.key }
        let key = try SigningKey(accessControl: acl, authenticationContext: auth)
        let pub = key.publicKey.x963Representation
        let path = reference(root,pub)
        try key.dataRepresentation.write(to:path, options:.withoutOverwriting)
        try files.setAttributes([.posixPermissions:0o600],ofItemAtPath:path.path)
        return ["publicKey": pub.base64EncodedString()]
    }
    guard let raw=request.publicKey, let pub=Data(base64Encoded:raw), pub.count==65 else { throw Failure.invalid }
    let path=reference(root,pub)
    guard try path.resourceValues(forKeys:[.isRegularFileKey,.isSymbolicLinkKey]).isRegularFile == true,
          try path.resourceValues(forKeys:[.isSymbolicLinkKey]).isSymbolicLink != true else { throw Failure.key }
    if request.operation == "available" {
        auth.interactionNotAllowed = true
        let key = try SigningKey(dataRepresentation: Data(contentsOf:path), authenticationContext:auth)
        guard key.publicKey.x963Representation==pub else { throw Failure.key }
        return ["available":"yes", "biometry":hasTouch ? "Touch ID" : "密码"]
    }
    if request.operation == "retire" {
        try files.removeItem(at:path)
        return ["retired":"yes"]
    }
    // 系统按「“e0”正在尝试……」拼句，这里只写动作。
    let labels = ["enroll":"登记这台 Mac 的确认密钥","recover":"凭恢复码启用新的确认密钥",
                  "phone":request.proposal == "enable" ? "重新开启手机访问" : "允许在五分钟内添加一台手机",
                  "rotate":"更换确认密钥","approve":"批准刚才核对过的改动"]
    guard request.operation=="sign", let label=labels[request.action ?? ""],
          let encoded=request.payload,let data=Data(base64Encoded:encoded),data.count<=4096 else { throw Failure.invalid }
    auth.localizedReason = request.action == "approve" ? "确认改动 " + (request.proposal ?? "") + "。" : label
    let key = try SigningKey(dataRepresentation: Data(contentsOf:path), authenticationContext:auth)
    guard key.publicKey.x963Representation==pub else { throw Failure.key }
    let sig = try key.signature(for:data)
    return ["signature":sig.rawRepresentation.base64EncodedString()]
}

do {
    umask(0o077)
    let input=try JSONDecoder().decode(Request.self,from:FileHandle.standardInput.readDataToEndOfFile())
    FileHandle.standardOutput.write(try JSONEncoder().encode(run(input)))
} catch {
    let err=error as NSError
    let summary = "本机安全隔区未完成请求（\(err.domain) \(err.code)）。\n"
    FileHandle.standardError.write(Data(summary.utf8))
    exit(1)
}
