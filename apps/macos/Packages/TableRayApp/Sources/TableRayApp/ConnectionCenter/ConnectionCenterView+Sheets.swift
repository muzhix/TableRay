import SwiftUI

/// Two-step modal creation sheet hosting `EnginePickerView` (Step 1) and `ConnectionFormView` (Step 2)
/// inside a single sheet with smart engine-switching state preservation (`ADR-0015`).
extension ConnectionCenterView {
    @ViewBuilder
    func editorSheetContent(for sheet: ConnectionEditorSheet) -> some View {
        switch sheet {
        case .create(.selectEngine):
            enginePickerSheetView
        case .create(.configure), .edit, .duplicate:
            connectionFormSheetView(for: sheet)
        }
    }

    var enginePickerSheetView: some View {
        EnginePickerView(
            catalog: engineCatalog,
            frequentEngines: ConnectionFormHelper.frequentEngines(from: profiles, catalog: engineCatalog),
            selectedEngine: $pickerSelectedEngine,
            onCancel: { editorSheet = nil },
            onContinue: { selected in
                advanceFromEnginePicker(to: selected)
            },
            onParseUri: parseConnectionUriForPicker,
            onImportParsedUri: applyParsedUriFromPicker
        )
        .frame(width: 680, height: 560)
    }

    func connectionFormSheetView(for sheet: ConnectionEditorSheet) -> some View {
        let isNew = switch sheet {
        case .create, .duplicate: true
        case .edit: false
        }
        let canChangeEngine = if case .create = sheet { true } else { false }
        let changeEngineAction: (() -> Void)? = canChangeEngine ? { returnToEnginePicker() } : nil
        let deleteAction: (() -> Void)? = isNew ? nil : {
            guard case let .edit(profileId) = sheet else { return }
            if let target = profiles.first(where: { $0.connectionId == profileId }) {
                editorSheet = nil
                requestDelete(target)
            }
        }
        let revision: UInt64? = if case let .edit(profileId) = sheet {
            profiles.first { $0.connectionId == profileId }?.configRevision
        } else {
            nil
        }
        return ConnectionFormView(
            draft: $draft,
            passwordInput: $passwordInput,
            sshPasswordInput: $sshPasswordInput,
            isCreatingNew: isNew,
            configRevision: revision,
            formResetToken: formResetToken,
            testResult: testResult,
            isTesting: isTesting,
            onChangeEngine: changeEngineAction,
            onCancel: { editorSheet = nil },
            onRequestDelete: deleteAction,
            onTestConnection: runFormTestConnection,
            onSave: {
                if saveDraft() != nil { editorSheet = nil }
            },
            onConnectNow: saveAndConnectFromSheet
        )
        .frame(width: 680, height: 620)
    }

    func parseConnectionUriForPicker(_ raw: String) -> Result<AppParsedConnectionUri, AppEngineError> {
        do {
            return try .success(engine.parseConnectionUri(raw))
        } catch let err as AppEngineError {
            return .failure(err)
        } catch {
            return .failure(
                AppEngineError(
                    category: .constraint,
                    uiDetail: error.localizedDescription,
                    nextAction: "请检查连接 URI 格式。"
                )
            )
        }
    }

    func beginNewDraft() {
        engineCatalog = engine.listEngineCatalog()
        testResult = nil
        passwordInput = ""
        sshPasswordInput = ""
        hasConfiguredCreationDraft = false
        let frequent = ConnectionFormHelper.frequentEngines(from: profiles, catalog: engineCatalog)
        pickerSelectedEngine = frequent.first
            ?? engineCatalog.first(where: \.isCompiledEnabled)?.engineKind
            ?? .mysql
        draft = ConnectionFormHelper.applyEngineSelection(
            pickerSelectedEngine,
            to: AppProfileDraft(),
            preserveGeneralFields: false
        )
        formResetToken = UUID()
        editorSheet = .create(step: .selectEngine)
    }

    func advanceFromEnginePicker(to selectedEngine: AppEngineKind) {
        pickerSelectedEngine = selectedEngine
        draft = ConnectionFormHelper.applyEngineSelection(
            selectedEngine,
            to: draft,
            preserveGeneralFields: hasConfiguredCreationDraft
        )
        hasConfiguredCreationDraft = true
        testResult = nil
        formResetToken = UUID()
        editorSheet = .create(step: .configure(engineKind: selectedEngine))
    }

    func returnToEnginePicker() {
        pickerSelectedEngine = draft.engineKind
        testResult = nil
        editorSheet = .create(step: .selectEngine)
    }

    func applyParsedUriFromPicker(_ parsed: AppParsedConnectionUri) {
        pickerSelectedEngine = parsed.engineKind
        draft = ConnectionFormHelper.makeDraft(from: parsed)
        passwordInput = parsed.password ?? ""
        sshPasswordInput = ""
        hasConfiguredCreationDraft = true
        testResult = nil
        formResetToken = UUID()
        editorSheet = .create(step: .configure(engineKind: parsed.engineKind))
    }
}
