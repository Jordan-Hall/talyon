import DeskKit
import UIKit
import UniformTypeIdentifiers

@MainActor
final class ProfileDocumentPicker: NSObject, UIDocumentPickerDelegate {
    private var pending: CheckedContinuation<URL?, Error>?
    private var picker: UIDocumentPickerViewController?

    func pick(from presenter: UIViewController, contentTypes: [UTType] = [.json, .plainText, .data]) async throws -> URL? {
        guard pending == nil else { throw ConnectionProblem("A file picker is already open.") }
        guard UIApplication.shared.applicationState == .active, presenter.viewIfLoaded?.window != nil,
              !presenter.isBeingDismissed, presenter.presentedViewController == nil else {
            throw ConnectionProblem("Return to the app before choosing a file.")
        }
        return try await withCheckedThrowingContinuation { continuation in
            pending = continuation
            let controller = UIDocumentPickerViewController(forOpeningContentTypes: contentTypes, asCopy: false)
            controller.allowsMultipleSelection = false
            controller.delegate = self
            picker = controller
            presenter.present(controller, animated: true)
        }
    }

    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        guard controller === picker else { return }
        finish(urls.first)
    }

    func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
        guard controller === picker else { return }
        finish(nil)
    }

    func cancel() {
        let controller = picker
        finish(nil)
        controller?.dismiss(animated: true)
    }

    private func finish(_ url: URL?) {
        let continuation = pending
        pending = nil
        picker = nil
        continuation?.resume(returning: url)
    }
}
