// gvnix's icon in the macOS menu bar, for people who use no terminal: it starts `gvnix serve
// --tray`, opens the page and stops the server. It never sees the page's token.
import AppKit
import ServiceManagement

let releases = "https://github.com/gvlnm/gvnix/releases"

final class App: NSObject, NSApplicationDelegate, NSMenuDelegate {
    private let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
    private var server: Server?
    private var ready = false
    /// Why the server is not running, when nobody stopped it.
    private var why: String?

    func applicationDidFinishLaunching(_: Notification) {
        item.button?.image = picture()
        let menu = NSMenu()
        menu.delegate = self
        item.menu = menu
        // started at login: nobody asked for the page
        let event = NSAppleEventManager.shared().currentAppleEvent
        let atLogin = event?.eventID == AEEventID(kAEOpenApplication)
            && event?.paramDescriptor(forKeyword: keyAEPropData)?.enumCodeValue
                == OSType(keyAELaunchedAsLogInItem)
        start(open: !atLogin)
        if let why, !atLogin { say("gvnix has not started", why) }
    }

    /// The app was opened again, in the Finder or in Launchpad.
    func applicationShouldHandleReopen(_: NSApplication, hasVisibleWindows _: Bool) -> Bool {
        openPage()
        return false
    }

    func applicationWillTerminate(_: Notification) { server?.stop() }

    private func start(open: Bool) {
        ready = false
        why = nil
        let gvnix = Bundle.main.bundleURL.appendingPathComponent("Contents/MacOS/gvnix")
        do {
            server = try Server(gvnix: gvnix, open: open) { [weak self] in self?.hear($0) }
        } catch {
            server = nil
            why = "gvnix does not start: \(error.localizedDescription)"
        }
        show()
    }

    private func hear(_ news: News) {
        switch news {
        case .ready:
            ready = true
        case let .ended(words):
            server = nil
            let text = words ?? "the server ended by itself"
            why = text.replacingOccurrences(
                of: "^gvnix: (serve: )?", with: "", options: .regularExpression)
            if !ready { say("gvnix has not started", why ?? text) }
            ready = false
        }
        show()
    }

    private func show() {
        item.button?.appearsDisabled = !ready
        let state = server == nil ? "gvnix: stopped" : ready ? "gvnix" : "gvnix: starting"
        item.button?.toolTip = state
        item.button?.setAccessibilityLabel(state)
    }

    // MARK: the menu, made anew each time it opens

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        func add(_ title: String, _ action: Selector?, _ key: String = "") -> NSMenuItem {
            let i = menu.addItem(withTitle: title, action: action, keyEquivalent: key)
            i.target = self
            return i
        }
        if let why {
            _ = add(why.count > 90 ? why.prefix(90) + "…" : why, nil)
            menu.addItem(.separator())
        }
        _ = add("Open gvnix", #selector(openPage))
        _ = add("Open a Terminal", #selector(openTerminal))
        _ = add("Settings…", #selector(openSettings), ",")
        _ = add(server == nil ? "Start" : "Stop", #selector(toggle))
        menu.addItem(.separator())
        let login = add("Start When I Log In", #selector(toggleLogin))
        login.state = SMAppService.mainApp.status == .enabled ? .on : .off
        _ = add("About gvnix", #selector(about))
        menu.addItem(.separator())
        _ = add("Quit gvnix", #selector(quit), "q")
    }

    @objc private func openPage() {
        if let server { server.open() } else { start(open: true) }
    }

    @objc private func openSettings() {
        if server == nil { start(open: false) }
        server?.settings()
    }

    /// `gvnix sh` in a window of the app that opens `.command` files: Terminal, unless the person
    /// chose another. It stays when the icon goes.
    @objc private func openTerminal() {
        guard let file = Bundle.main.url(forResource: "gvnix sh", withExtension: "command") else {
            return say("The terminal does not start", "A part of gvnix.app is missing.")
        }
        NSWorkspace.shared.open(file, configuration: .init()) { [weak self] _, error in
            guard let error else { return }
            DispatchQueue.main.async {
                self?.say("The terminal does not start", error.localizedDescription)
            }
        }
    }

    @objc private func toggle() {
        if let server {
            server.stop()
            self.server = nil
            ready = false
            show()
        } else {
            start(open: false)
        }
    }

    @objc private func toggleLogin() {
        let me = SMAppService.mainApp
        do {
            if me.status == .enabled { try me.unregister() } else { try me.register() }
            // the person has switched it off in System Settings before; only they can undo that
            if me.status == .requiresApproval { SMAppService.openSystemSettingsLoginItems() }
        } catch {
            say("macOS did not accept the change", error.localizedDescription)
        }
    }

    @objc private func about() {
        let text = NSMutableAttributedString(
            string: """
                Unix commands and a page to use them in your browser. The page works only on this \
                computer, and changes nothing unless you ask.

                Free software: GPL-3.0-or-later, without any warranty.

                """,
            attributes: [.font: NSFont.systemFont(ofSize: 11), .foregroundColor: NSColor.labelColor])
        text.append(NSAttributedString(
            string: "Releases", attributes: [.link: releases, .font: NSFont.systemFont(ofSize: 11)]))
        NSApp.activate(ignoringOtherApps: true)
        NSApp.orderFrontStandardAboutPanel(options: [.credits: text])
    }

    @objc private func quit() { NSApp.terminate(nil) }

    private func say(_ title: String, _ text: String) {
        let a = NSAlert()
        a.messageText = title
        a.informativeText = text
        NSApp.activate(ignoringOtherApps: true)
        a.runModal()
    }

    /// `>_` cut out of a rounded square. A template: macOS colours it for the light and the dark
    /// menu bar. The drawing is the page's icon, 16 to a side.
    private func picture() -> NSImage {
        let image = NSImage(size: NSSize(width: 16, height: 16), flipped: true) { all in
            NSColor.black.setFill()
            NSBezierPath(roundedRect: all, xRadius: 4, yRadius: 4).fill()
            NSGraphicsContext.current?.compositingOperation = .destinationOut
            let line = NSBezierPath()
            line.lineWidth = 1.6
            line.lineCapStyle = .round
            line.lineJoinStyle = .round
            line.move(to: NSPoint(x: 4, y: 5))
            line.line(to: NSPoint(x: 7, y: 8))
            line.line(to: NSPoint(x: 4, y: 11))
            line.move(to: NSPoint(x: 8.5, y: 11))
            line.line(to: NSPoint(x: 12, y: 11))
            NSColor.black.setStroke()
            line.stroke()
            return true
        }
        image.isTemplate = true
        return image
    }
}

let app = NSApplication.shared
let delegate = App()
app.delegate = delegate
app.setActivationPolicy(.accessory)
app.run()
