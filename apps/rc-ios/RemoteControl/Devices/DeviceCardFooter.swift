import SwiftUI

/// Chips and action buttons below a device card's header. Side by side when they fit,
/// stacked on narrow cards so nothing clips.
struct DeviceCardFooter: View {
    let model: AppModel
    let status: DeviceStatus

    var body: some View {
        if #available(iOS 16.0, *) {
            ViewThatFits(in: .horizontal) {
                wideLayout
                stackedLayout
            }
        } else {
            // iOS 15: always stack so nothing clips on narrow cards.
            stackedLayout
        }
    }

    private var wideLayout: some View {
        HStack(spacing: Theme.Spacing.s) {
            if status.hasChips {
                DeviceChipRow(status: status)
            }
            Spacer(minLength: Theme.Spacing.s)
            DeviceActionButtons(model: model, status: status)
        }
    }

    private var stackedLayout: some View {
        VStack(alignment: .leading, spacing: Theme.Spacing.s) {
            if status.hasChips {
                DeviceChipRow(status: status)
            }
            if status.hasActions {
                DeviceActionButtons(model: model, status: status)
            }
        }
    }
}
