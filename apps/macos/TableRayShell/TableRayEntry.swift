import AppKit
import Darwin
import SwiftUI
import TableRayApp

@main
struct TableRayShellApp: App {
    @NSApplicationDelegateAdaptor(TableRayShellAppDelegate.self) private var appDelegate

    init() {
        TableRayShellAppDelegate.recordLaunchStart()
        TableRayBootstrap.applyEarlyAppearance()
    }

    var body: some Scene {
        TableRayAppScenes.makeMainScenes()
    }
}

@MainActor
final class TableRayShellAppDelegate: NSObject, NSApplicationDelegate {
    private static var launchStartUptime: TimeInterval = ProcessInfo.processInfo.systemUptime

    static func recordLaunchStart() {
        launchStartUptime = ProcessInfo.processInfo.systemUptime
    }

    func applicationDidFinishLaunching(_: Notification) {
        if CommandLine.arguments.contains("--benchmark-cold-start") {
            let elapsedMs = (ProcessInfo.processInfo.systemUptime - Self.launchStartUptime) * 1000.0
            let rssMib = Self.currentPhysicalFootprintMiB()
            print(String(format: "COLD_START_MS=%.2f", elapsedMs))
            print(String(format: "IDLE_RSS_MIB=%.2f", rssMib))
            fflush(stdout)
            NSApplication.shared.terminate(nil)
            return
        }
        TableRayBootstrap.didFinishLaunching()
    }

    func applicationDockMenu(_: NSApplication) -> NSMenu? {
        TableRayBootstrap.makeDockMenu()
    }

    func applicationShouldHandleReopen(_: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        TableRayBootstrap.handleDockReopen(hasVisibleWindows: flag)
    }

    func applicationShouldTerminate(_: NSApplication) -> NSApplication.TerminateReply {
        TableRayBootstrap.shouldTerminateApplication()
    }

    private static func currentPhysicalFootprintMiB() -> Double {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(
            MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size
        )
        let kernResult = withUnsafeMutablePointer(to: &info) { ptr in
            ptr.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { intPtr in
                task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), intPtr, &count)
            }
        }
        if kernResult == KERN_SUCCESS {
            return Double(info.phys_footprint) / (1024.0 * 1024.0)
        }
        return 0.0
    }
}
