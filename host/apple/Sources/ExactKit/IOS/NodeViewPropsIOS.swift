#if os(iOS) || os(tvOS)
import UIKit

extension NodeView {
    func applyProps(set: [String: String], clear: [String]) {
        if set.isEmpty && clear.isEmpty && storedProps.isEmpty {
            syncMaterial()
            if textArea != nil { applyTextArea(value: nil) }
            if let f = field { applyField(f, value: nil) }
            if (a11yDirty & A11yDirty.hidden) != 0 || hidesAccessibility {
                if super.accessibilityElementsHidden != hidesAccessibility {
                    if hidesAccessibility { a11yDirty |= A11yDirty.hidden }
                    super.accessibilityElementsHidden = hidesAccessibility
                }
            }
            if (a11yDirty & A11yDirty.traits) != 0 || ariaUnavailable {
                if heldAccessibilityTraits.contains(.notEnabled) != ariaUnavailable {
                    accessibilityTraits = heldAccessibilityTraits.symmetricDifference(.notEnabled)
                }
            }
            if (a11yDirty & A11yDirty.labelOrId) != 0 {
                if extras?.storedAccessibilityIdentifier != nil { accessibilityIdentifier = nil }
                if !isParagraph, extras?.storedAccessibilityLabel != nil { accessibilityLabel = nil }
            }
            if isParagraph { updateTextAccessibility() }
            if actsAsButton {
                isAccessibilityElement = true
                var t = heldAccessibilityTraits
                t.insert(.button); t.remove(.link); t.remove(.selected)
                accessibilityTraits = t
                setAccessibilityToggle(nil)
            } else if kind == "image" {
                updateImageAccessibility()
            }
            if #available(iOS 18, tvOS 18, *) {
                if (a11yDirty & A11yDirty.expanded) != 0 {
                    accessibilityExpandedStatus = .unsupported
                    a11yDirty &= ~A11yDirty.expanded
                }
            }
            if kind == "image", imageSource != nil {
                loadGeneration += 1; presenter?.session?.rasters?.cancel(id)
                raster = nil; imageSource = nil; clearSymbol(); image = nil; presenter?.intrinsic(id, nil)
                if imageLayer != nil { applyImageLayer() }
            }
            if kind == "iframe" || kind == "native" { updateEmbedded() }
            video?.update()
            if !boxLayerDisplayed || drawsPaint || layer.contents != nil || firstDraw != nil { setNeedsDisplay() }
            return
        }
        var popoverTouched = false, fixedHiddenTouched = false, fixedHostTouched = false
        var listMarkerTouched = false, paragraphPropTouched = false, declaredParentTouched = false
        var textGeomTouched = false, groupedSepTouched = false, symbolTouched = false
        var inertTouched = false, kbDismissTouched = false, materialTouched = false
        var boxExtCleared = false
        for k in clear {
            switch k {
            case "action": cancelSurfaceControls()
            case "scrollLeft": pendingScrollLeft = nil
            case "scrollTop": pendingScrollTop = nil
            case "popover": popoverTouched = true
            case "fixedHidden": fixedHiddenTouched = true
            case "fixedHost": fixedHostTouched = true
            case "listMarker": listMarkerTouched = true
            case "declaredParent": declaredParentTouched = true
            case "boxExtension": boxExtCleared = true
            case "textOffset", "textLeft", "textWidth": textGeomTouched = true
            case "groupedSeparator": groupedSepTouched = true
            case "symbolEffectValue", "symbolColorWritten", "symbolFillRule", "symbolAsset": symbolTouched = true
            case "inert": inertTouched = true
            case "keyboardDismissMode": kbDismissTouched = true
            case "backgroundMaterial", "defaultSurface", "glassGroup", "glassGroupAuto": materialTouched = true
            default: break
            }
            if isParagraph && Self.paragraphProps.contains(k) { paragraphPropTouched = true }
        }
        for (k, v) in set {
            switch k {
            case "scrollLeft": if let left = Double(v), left.isFinite { pendingScrollLeft = left; askedToScroll() }
            case "scrollTop": if let top = Double(v), top.isFinite { pendingScrollTop = top; askedToScroll() }
            case "scrollZoom": if let zoom = Double(v), zoom.isFinite, zoom > 0 { more.pendingZoom = zoom }
            case "popover": popoverTouched = true
            case "fixedHidden": fixedHiddenTouched = true
            case "fixedHost": fixedHostTouched = true
            case "listMarker": listMarkerTouched = true
            case "declaredParent": declaredParentTouched = true
            case "textOffset", "textLeft", "textWidth": textGeomTouched = true
            case "groupedSeparator": groupedSepTouched = true
            case "symbolEffectValue", "symbolColorWritten", "symbolFillRule", "symbolAsset": symbolTouched = true
            case "inert": inertTouched = true
            case "keyboardDismissMode": kbDismissTouched = true
            case "backgroundMaterial", "defaultSurface", "glassGroup", "glassGroupAuto": materialTouched = true
            default: break
            }
            if isParagraph && Self.paragraphProps.contains(k) { paragraphPropTouched = true }
        }
        let wasOutOfFlow = popoverTouched ? ["absolute", "fixed"].contains(layoutPosition) : false
        // One assignment: `props` tells the presenter of each.
        var next = storedProps
        for k in clear { next.removeValue(forKey: k) }
        for (k, v) in set { next[k] = v }
        props = next
        let value = fieldValueWrite(set: set, clear: clear)
        if popoverTouched { popoverFlowChanged(wasOutOfFlow: wasOutOfFlow) }
        if fixedHiddenTouched { isHidden = hostHidden }
        if fixedHostTouched { presenter?.fixedOverlay.noteHost(id) }
        if listMarkerTouched { layoutProseMarker() }
        if paragraphPropTouched { invalidateText() }
        #if os(iOS)
        if declaredParentTouched { syncPortalRelay() }
        if let edges = set["boxExtension"]?.split(separator: " ").compactMap({ Double($0) }), edges.count == 4 {
            setExtension(UIEdgeInsets(top: edges[0], left: edges[3], bottom: edges[2], right: edges[1]))
        } else if boxExtCleared {
            setExtension(.zero)
        }
        let nativeList = kind == "list" && next["listStyle"] != nil
        if groupedOwner != nativeList { groupedOwner = nativeList; syncScroll() }
        #endif
        if disabled { pressEpoch &+= 1; cancelPressContact() }
        if storedProps["inert"] == "true" {
            cancelPressContactsInSubtree()
            if inertTouched { presenter?.cancelInertPointers(under: self) }
        }
        swipeOwner = storedProps["swipeContent"] != nil
        if isParagraph && textGeomTouched { textRasterGeometryChanged() }
        if groupedSepTouched { applyGroupedSeparator() }
        if symbolTouched { updateSymbol() }
        if (pendingScrollLeft ?? 0) != 0 || (pendingScrollTop ?? 0) != 0 { needScroll() }
        if inertTouched {
            let ownInert = storedProps["inert"] == "true"
            if ownInert { endEditing(true) }
            isUserInteractionEnabled = !ownInert
        }
        if (a11yDirty & A11yDirty.hidden) != 0 || hidesAccessibility {
            if super.accessibilityElementsHidden != hidesAccessibility {
                if hidesAccessibility { a11yDirty |= A11yDirty.hidden }
                super.accessibilityElementsHidden = hidesAccessibility
            }
        }
        if kbDismissTouched { presenter?.keyboardDismissalCommitted(self) }
        if presenter?.fieldSelections.isComposing(self) == true, !compositionAllowedByProps {
            endCompositionForStateChange(incomingValue: value != nil)
        }
        syncMaterial(always: materialTouched)
        if kind == "textarea" || textArea != nil { applyTextArea(value: value) }
        if let f = field {
            applyField(f, value: value, emojiPickerChanged: set["emojiPicker"] != nil || clear.contains("emojiPicker"))
        }
        #if os(iOS)
        if value != nil { headerSearch?.valueWritten() }
        #endif
        let notEnabled = disabled || ariaUnavailable
        if (a11yDirty & A11yDirty.traits) != 0 || notEnabled {
            if heldAccessibilityTraits.contains(.notEnabled) != notEnabled {
                accessibilityTraits = heldAccessibilityTraits.symmetricDifference(.notEnabled)
            }
        }
        let testId = storedProps["testId"]
        if (a11yDirty & A11yDirty.labelOrId) != 0 || testId != nil {
            if extras?.storedAccessibilityIdentifier != testId { accessibilityIdentifier = testId }
        }
        if !isParagraph {
            let a11yLabel = storedProps["accessibilityLabel"]
            if (a11yDirty & A11yDirty.labelOrId) != 0 || a11yLabel != nil {
                if extras?.storedAccessibilityLabel != a11yLabel { accessibilityLabel = a11yLabel }
            }
        }
        let buttonRoleTraits: UIAccessibilityTraits = [.button, .link, .selected, .toggleButton]
        if isParagraph { updateTextAccessibility() }
        if actsAsButton {
            if !heldAccessibilityElement { isAccessibilityElement = true }
            let link = storedProps["accessibilityRole"] == "link" && !listRow
            var t = heldAccessibilityTraits
            t.remove(.image)
            t.insert(link ? .link : .button); t.remove(link ? .button : .link)
            let current = storedProps["accessibilityCurrent"].map { !["", "false"].contains($0) } ?? false
            if storedProps["accessibilitySelected"] == "true" || current { t.insert(.selected) } else { t.remove(.selected) }
            accessibilityTraits = t
            setAccessibilityToggle(pressedState)
            if let checked = checkedRole { setAccessibilityChecked(checked.role, checked.state) }
        } else if rangeRole != nil {
            if !heldAccessibilityElement { isAccessibilityElement = true }
            let stale = buttonRoleTraits.union(.image)
            if !heldAccessibilityTraits.isDisjoint(with: stale) {
                accessibilityTraits = heldAccessibilityTraits.subtracting(stale)
            }
            accessibilityValue = rangeValueText
        } else if kind == "image" || storedProps["accessibilityRole"] == "img" {
            if !heldAccessibilityTraits.isDisjoint(with: buttonRoleTraits) {
                accessibilityTraits = heldAccessibilityTraits.subtracting(buttonRoleTraits)
            }
            updateImageAccessibility()
        } else {
            if !isParagraph, heldAccessibilityElement { isAccessibilityElement = false }
            let stale = buttonRoleTraits.union(.image)
            if (a11yDirty & A11yDirty.traits) != 0, !heldAccessibilityTraits.isDisjoint(with: stale) {
                accessibilityTraits = heldAccessibilityTraits.subtracting(stale)
            }
            let gripPressedValue = isPlainReorderGrip ? pressedState.map { $0 == "mixed" ? "2" : $0 == "true" ? "1" : "0" } : nil
            if !isParagraph, gripPressedValue != nil || (a11yDirty & A11yDirty.value) != 0 {
                if accessibilityValue != gripPressedValue { accessibilityValue = gripPressedValue }
            }
        }
        if #available(iOS 18, tvOS 18, *) {
            let expanded = storedProps["accessibilityExpanded"]
            if expanded != nil || (a11yDirty & A11yDirty.expanded) != 0 {
                if expanded != nil { a11yDirty |= A11yDirty.expanded } else { a11yDirty &= ~A11yDirty.expanded }
                accessibilityExpandedStatus = expanded.map { $0 == "true" ? .expanded : .collapsed } ?? .unsupported
            }
        }
        let adj = adjustsRange && !actsAsButton
        if (a11yDirty & A11yDirty.traits) != 0 || adj {
            if heldAccessibilityTraits.contains(.adjustable) != adj {
                accessibilityTraits = heldAccessibilityTraits.symmetricDifference(.adjustable)
            }
        }
        if kind == "image", let src = storedProps["imageSource"], src != imageSource { loadImage(src) }
        if kind == "image", storedProps["imageSource"] == nil, imageSource != nil {
            loadGeneration += 1; presenter?.session?.rasters?.cancel(id)
            raster = nil; imageSource = nil; clearSymbol(); image = nil; presenter?.intrinsic(id, nil)
            if imageLayer != nil { applyImageLayer() }
        }
        if kind == "iframe" || kind == "native" || web != nil { updateEmbedded() }
        video?.update()
        let boxPropTouched = boxExtCleared || listMarkerTouched || groupedSepTouched || materialTouched
            || set["boxExtension"] != nil
            || (kind == "control" && (storedProps["type"] == "progress" || set["type"] != nil || set["value"] != nil || clear.contains("value")))
        if !boxLayerDisplayed || drawsPaint || boxPropTouched || hasContentTransition || firstDraw != nil {
            let wordsOnly = isParagraph && set.keys.allSatisfy { $0 == "text" } && clear.allSatisfy { $0 == "text" }
            if !wordsOnly || !canRasterText { setNeedsDisplay() }
        }
    }
}
#endif
