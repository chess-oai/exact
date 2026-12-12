// @ref LLP 1104 D4–D5: fonts are ready before the first runtime layout; a
// field's chrome is measured when the first field of its kind is laid out.
#if os(iOS) || os(tvOS)
import UIKit
import CExact
extension ExactSession {
    func installControlText() { installControlText(on: text) }
    func installControlText(on engine: TextEngine) {
        engine.fieldChrome = fieldChrome
        engine.buttonMeasurements = buttonMeasurements
        engine.segmentedMeasurements = segmentedMeasurements
        Owner.shared.sync {
            engine.measuring.fieldChrome = fieldChrome
            engine.measuring.buttonMeasurements = buttonMeasurements
            engine.measuring.segmentedMeasurements = segmentedMeasurements
        }
        runtime.on { () -> Void in
            exact_set_control_text(runtime.rt, TextEngine.controlText, TextEngine.fieldChromeMeasure)
            exact_set_button_measure(runtime.rt, TextEngine.buttonMeasure)
            exact_set_segmented_measure(runtime.rt, TextEngine.segmentedMeasure)
        }
        // At the session's traits before its first plan's first layout, on every path to it; after, a trait change
        // configures them and asks again (`controlTextChanged`)
        if !booted { primeControlText() }
    }
    func primeControlText() {
        let traits = view?.traitCollection ?? presenter.viewport.traitCollection
        _ = fieldChrome.configure(traits)
        _ = buttonMeasurements.configure(traits, in: view ?? presenter.viewport)
        segmentedMeasurements.configure(traits, in: view ?? presenter.viewport)
    }
    func controlTextChanged() {
        guard state != .destroyed else { return }
        // A callback main serves for the owner can tell the owner nothing (LLP 1072 T5): defer so the caches stay
        // unupdated until the main queue's next turn, when the runtime can hear the changed traits.
        if Owner.shared.isServingMain {
            guard !controlTextOwed else { return }
            controlTextOwed = true
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                controlTextOwed = false
                controlTextChanged()
            }
            return
        }
        let traits = view?.traitCollection ?? presenter.viewport.traitCollection
        let fields = fieldChrome.configure(traits), buttons = buttonMeasurements.configure(traits, in: view ?? presenter.viewport)
        let segments = segmentedMeasurements.configure(traits, in: view ?? presenter.viewport)
        if (fields || buttons || segments), booted {
            apply(runtime.on { runtime.read(exact_control_text_changed(runtime.rt)) })
        }
    }
}
#endif
