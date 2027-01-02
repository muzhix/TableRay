import SwiftUI

/// Attaches M4 `CreateTableSheet` and `ImportWizardSheet` modals to `ConnectedWorkspaceView`.
struct WorkspaceM4SheetsModifier: ViewModifier {
    @Bindable var controller: ConnectedWorkspaceController

    func body(content: Content) -> some View {
        content
            .sheet(item: $controller.activeCreateTablePresentation) { createTableSheet($0) }
            .sheet(item: $controller.activeImportPresentation) { importWizardSheet($0) }
    }

    private func createTableSheet(_ presentation: ActiveCreateTablePresentation) -> some View {
        CreateTableSheet(
            connectionId: controller.profile.connectionId,
            configRevision: controller.profile.configRevision,
            accountContext: controller.capabilityMatrix?.accountContext
                ?? "\(controller.profile.username)@\(controller.profile.host):\(controller.profile.port)",
            environmentTag: controller.profile.environmentTag,
            safetyProfile: controller.profile.safetyProfile,
            capabilityMatrix: controller.capabilityMatrix,
            engineKind: controller.profile.engineKind,
            database: presentation.database,
            schema: presentation.schema,
            onPreviewPlan: { draft in
                controller.previewCreateTablePlan(draft: draft)
            },
            onCreateTable: { draft, confirmText in
                await controller.applyCreateTable(draft: draft, protectedConfirmationText: confirmText)
            },
            onDismiss: {
                controller.activeCreateTablePresentation = nil
            }
        )
    }

    private func importWizardSheet(_ presentation: ActiveImportPresentation) -> some View {
        ImportWizardSheet(
            target: presentation.target,
            environmentTag: controller.profile.environmentTag,
            safetyProfile: controller.profile.safetyProfile,
            targetColumns: presentation.targetColumns,
            onPrecheck: { spec in
                await controller.previewCsvImport(spec: spec)
            },
            onStartImport: { spec, confirmText in
                await controller.startCsvImport(spec: spec, protectedConfirmationText: confirmText)
            },
            onExportRemaining: { taskId, outputPath in
                controller.exportImportRemainingCsv(taskId: taskId, outputPath: outputPath)
            },
            onCancelActiveImport: {
                controller.cancelActiveImportTask()
            },
            onDismiss: {
                controller.activeImportPresentation = nil
            }
        )
    }
}
