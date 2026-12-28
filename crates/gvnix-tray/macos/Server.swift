// The server's process, as src/server.rs for Windows: `gvnix serve --tray` says `ready ADDRESS`,
// opens the page for the line `open`, and ends with its commands when its stdin ends, so also
// when the icon crashes.
import Foundation

enum News {
    case ready
    /// It ended by itself; its last words, when it had any.
    case ended(String?)
}

final class Server {
    private let process = Process()
    private let stdin = Pipe()
    /// Set by `stop`: what the server still tells is of no interest.
    private var stopped = false

    var pid: Int32 { process.processIdentifier }

    /// `tell` is called on the main queue.
    init(gvnix: URL, open: Bool, arguments: [String] = [], tell: @escaping (News) -> Void) throws {
        // a server that is gone must not end us when we write to it
        signal(SIGPIPE, SIG_IGN)
        let out = Pipe()
        let err = Pipe()
        process.executableURL = gvnix
        process.arguments = ["serve", "--tray"] + (open ? ["--open"] : []) + arguments
        process.standardInput = stdin
        process.standardOutput = out
        process.standardError = err
        try process.run()

        let done = DispatchGroup()
        let queue = DispatchQueue.global()
        var last: String?
        queue.async(group: done) {
            Server.lines(err.fileHandleForReading) { last = $0 }
        }
        queue.async(group: done) { [weak self] in
            Server.lines(out.fileHandleForReading) { line in
                guard line.hasPrefix("ready ") else { return }
                DispatchQueue.main.async {
                    if let me = self, !me.stopped { tell(.ready) }
                }
            }
        }
        done.notify(queue: .main) { [weak self] in
            if let me = self, !me.stopped { tell(.ended(last)) }
        }
    }

    private static func lines(_ from: FileHandle, _ each: (String) -> Void) {
        var rest = Data()
        while true {
            let some = from.availableData
            if some.isEmpty { break }
            rest.append(some)
            while let end = rest.firstIndex(of: 10) {
                let line = String(decoding: rest[rest.startIndex..<end], as: UTF8.self)
                rest = Data(rest[(end + 1)...])
                if !line.trimmingCharacters(in: .whitespaces).isEmpty { each(line) }
            }
        }
        if !rest.isEmpty { each(String(decoding: rest, as: UTF8.self)) }
    }

    func open() { ask("open\n") }

    /// Opens the page at its settings, once the server is ready.
    func settings() { ask("settings\n") }

    /// An error means that the server is gone, which `ended` tells too.
    private func ask(_ what: String) {
        try? stdin.fileHandleForWriting.write(contentsOf: Data(what.utf8))
    }

    /// Asks the server to end, then makes it.
    func stop() {
        stopped = true
        try? stdin.fileHandleForWriting.close()
        let limit = Date().addingTimeInterval(3)
        while process.isRunning && Date() < limit { usleep(20_000) }
        if process.isRunning { kill(process.processIdentifier, SIGKILL) }
    }
}
