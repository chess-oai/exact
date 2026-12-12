package dev.exact.canvas

import android.view.accessibility.AccessibilityNodeInfo
import android.widget.FrameLayout
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31], manifest = Config.NONE)
class AccessTest {
    /** One node of a statement, in the words `presenter::access::Presenter::reader_access` writes: each the view's
     * top 100 by 20 pixels. */
    class Said(
        val id: Int, val parent: Int, val role: Int, val name: String = "",
        val set: Pair<Int, Int> = 0 to 0, val grid: List<Int> = listOf(0, 0, 0, 0),
        val actions: List<Pair<Int, String>> = emptyList(),
        val flags: Int = 0, val range: List<Float> = listOf(0f, 0f, 0f),
        val value: String = "", val hint: String = "", val testId: String = "", val roleDescription: String = "",
    )

    companion object {
        /** A statement of the page telling [nodes], whole or with [changes] (four words a change), as the reader is given it. */
        fun statement(nodes: List<Said>, changes: List<Int>? = null, surface: Int = 0): IntArray {
            val w = mutableListOf(1, surface, if (changes == null) 1 else 0, 0)
            fun string(s: String) {
                val bytes = s.toByteArray(Charsets.UTF_8)
                w.add(bytes.size)
                for (part in bytes.toList().chunked(4)) w.add(part.foldIndexed(0) { i, word, b -> word or ((b.toInt() and 255) shl (i * 8)) })
            }
            string("")
            w.add((changes?.size ?: 0) / 4)
            changes?.let(w::addAll)
            w.add(nodes.size)
            for (n in nodes) {
                w.addAll(listOf(n.id, n.parent, n.id, n.role, n.flags, 0, 0, 100, 20))
                w.addAll(n.range.map { java.lang.Float.floatToIntBits(it) })
                w.addAll(listOf(n.set.first, n.set.second))
                w.addAll(n.grid)
                for (s in listOf(n.name, n.value, n.hint, n.testId, n.roleDescription)) string(s)
                w.add(n.actions.size)
                for ((id, name) in n.actions) { w.add(id); string(name) }
            }
            return w.toIntArray()
        }
    }

    private fun told(nodes: List<Said>): Access {
        val access = Access(FrameLayout(RuntimeEnvironment.getApplication()))
        access.told(Access.Told(statement(nodes)))
        return access
    }

    @Test @Config(shadows = [Acts::class]) fun spinButtonOffersResetAlongsideItsRangeSteps() {
        val access = told(listOf(Said(3, 0, Access.SPIN_BUTTON, "Quantity",
            actions = listOf(9 to "Reset quantity", 0x80000009.toInt() to "Clear quantity"), flags = Access.RANGE or Access.FORWARD or Access.BACKWARD)))
        val actions = access.provider.createAccessibilityNodeInfo(3)!!.actionList
        val reset = actions.single { it.label == "Reset quantity" }
        val clear = actions.single { it.label == "Clear quantity" }
        Acts.targets.clear()
        assertTrue(access.provider.performAction(3, reset.id, null))
        assertTrue(access.provider.performAction(3, clear.id, null))
        assertEquals(listOf(3 to 9, 3 to 0x80000009.toInt()), Acts.targets)
        assertTrue(actions.contains(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_FORWARD))
        assertTrue(actions.contains(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_BACKWARD))
    }

    /** A table of a header row whose first cell spans two columns, and a body whose row header spans two rows: the
     * table says its rows and columns, each cell its place and its spans, a header cell is a heading, and a row is
     * no item. */
    @Test fun aTablesCellsSayTheirPlacesAndSpans() {
        val cell = Access.CELL; val col = Access.COLUMN_HEADER; val row = Access.ROW
        val access = told(listOf(
            Said(1, 0, Access.TABLE, grid = listOf(0, 3, 0, 3)),
            Said(2, 1, Access.CAPTION),
            Said(3, 1, row, grid = listOf(1, 1, 1, 3)),
            Said(4, 3, col, "Move", grid = listOf(1, 1, 1, 2)),
            Said(5, 3, col, "Power", grid = listOf(1, 1, 3, 1)),
            Said(6, 1, row, grid = listOf(2, 1, 1, 3)),
            Said(7, 6, Access.ROW_HEADER, "Tackle", grid = listOf(2, 2, 1, 1)),
            Said(8, 6, cell, "Normal", grid = listOf(2, 1, 2, 1)),
            Said(9, 6, cell, "40", grid = listOf(2, 1, 3, 1)),
            Said(10, 1, row, grid = listOf(3, 1, 1, 3)),
            Said(11, 10, cell, "Physical", grid = listOf(3, 1, 2, 1)),
            Said(12, 10, cell, "35", grid = listOf(3, 1, 3, 1)),
        ))
        val info = { id: Int -> access.provider.createAccessibilityNodeInfo(id)!! }
        val table = info(1).collectionInfo!!
        assertEquals(listOf(3, 3, AccessibilityNodeInfo.CollectionInfo.SELECTION_MODE_NONE), listOf(table.rowCount, table.columnCount, table.selectionMode))
        assertFalse(table.isHierarchical)
        @Suppress("DEPRECATION")
        fun place(id: Int) = info(id).collectionItemInfo!!.let { listOf(it.rowIndex, it.rowSpan, it.columnIndex, it.columnSpan, if (it.isHeading) 1 else 0) }
        assertEquals(listOf(0, 1, 0, 2, 1), place(4))
        assertEquals(listOf(0, 1, 2, 1, 1), place(5))
        assertEquals(listOf(1, 2, 0, 1, 1), place(7))
        assertEquals(listOf(1, 1, 1, 1, 0), place(8))
        assertEquals(listOf(2, 1, 1, 1, 0), place(11))
        assertEquals(listOf(2, 1, 2, 1, 0), place(12))
        assertTrue(info(4).isHeading); assertTrue(info(7).isHeading); assertFalse(info(8).isHeading)
        for (id in listOf(2, 3, 6)) assertNull("node $id", info(id).collectionItemInfo)
        assertNull(info(2).collectionInfo)
    }

    /** A table whose rows the statement does not place (no table formation laid it out) is no collection, and its
     * cells are no items: TalkBack reads them as groups rather than in places that are not theirs. */
    @Test fun aTableWithNoPlacesIsNoCollection() {
        val access = told(listOf(
            Said(1, 0, Access.TABLE),
            Said(2, 1, Access.ROW),
            Said(3, 2, Access.CELL, "40"),
        ))
        assertNull(access.provider.createAccessibilityNodeInfo(1)!!.collectionInfo)
        assertNull(access.provider.createAccessibilityNodeInfo(3)!!.collectionItemInfo)
    }

    /** A description list is a list of its terms: each term its place among them, a definition none. */
    @Test fun aDescriptionListCountsItsTerms() {
        val access = told(listOf(
            Said(1, 0, Access.DESCRIPTION_LIST, set = 0 to 2),
            Said(2, 1, Access.TERM, "Type", set = 1 to 2),
            Said(3, 1, Access.DEFINITION, "Electric"),
            Said(4, 1, Access.TERM, "Weight", set = 2 to 2),
            Said(5, 1, Access.DEFINITION, "6 kg"),
        ))
        val info = { id: Int -> access.provider.createAccessibilityNodeInfo(id)!! }
        val list = info(1).collectionInfo!!
        assertEquals(listOf(2, 1), listOf(list.rowCount, list.columnCount))
        assertNull(info(1).collectionItemInfo)
        val second = info(4).collectionItemInfo!!
        assertEquals(listOf(1, 1, 0, 1), listOf(second.rowIndex, second.rowSpan, second.columnIndex, second.columnSpan))
        assertNull(info(3).collectionItemInfo)
    }

    /** A drawn spin button is what TalkBack steps by swiping up and down, a SeekBar, which only steps (a drawn range
     * takes no value set to it); its value is its number, not a float's "3.0". */
    @Test fun aSpinButtonIsAdjustableAndSaysItsNumber() {
        val access = told(listOf(
            Said(1, 0, Access.SPIN_BUTTON, "Floor", flags = Access.RANGE or Access.FORWARD or Access.BACKWARD, range = listOf(1f, 100f, 3f)),
        ))
        val info = access.provider.createAccessibilityNodeInfo(1)!!
        assertEquals("android.widget.SeekBar", info.className)
        assertEquals(listOf(1f, 100f, 3f), info.rangeInfo!!.let { listOf(it.min, it.max, it.current) })
        assertEquals("3", info.stateDescription)
        val actions = info.actionList.map { it.id }
        assertTrue(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_FORWARD.id in actions)
        assertTrue(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_BACKWARD.id in actions)
        assertFalse(AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_PROGRESS.id in actions)
    }

    /** A node a held press drags offers TalkBack's Start drag (LLP 1094.000 D9), which asks exact2 for the drag. */
    @Test @Config(sdk = [32], shadows = [Acts::class]) fun aNodeThatDragsOffersStartDrag() {
        Acts.asked.clear()
        val access = told(listOf(Said(1, 0, Access.GROUP, "Ochre dunes", flags = Access.DRAG), Said(2, 0, Access.BUTTON, "Open", flags = Access.CLICK)))
        val start = android.R.id.accessibilityActionDragStart
        assertTrue(start in access.provider.createAccessibilityNodeInfo(1)!!.actionList.map { it.id })
        assertFalse(start in access.provider.createAccessibilityNodeInfo(2)!!.actionList.map { it.id })
        assertTrue(access.provider.performAction(1, start, null))
        assertFalse(access.provider.performAction(2, start, null))
        assertEquals(listOf(1 to 6), Acts.asked)
    }

    /** Android 12, which has no Start drag (API 32 adds it), offers none and takes none. */
    @Test @Config(shadows = [Acts::class]) fun noStartDragBeforeApi32() {
        Acts.asked.clear()
        val access = told(listOf(Said(1, 0, Access.GROUP, "Ochre dunes", flags = Access.DRAG)))
        assertTrue(access.provider.createAccessibilityNodeInfo(1)!!.actionList.none { it.id == android.R.id.accessibilityActionDragStart })
        assertFalse(access.provider.performAction(1, android.R.id.accessibilityActionDragStart, null))
        assertEquals(listOf<Pair<Int, Int>>(), Acts.asked)
    }

    /**
     * A service's drag begins on the tree's own view (LLP 1094.000 D9), where Android keeps its mark: the node that
     * asked offers Cancel beside its Start while the view does, its Cancel is the view's, and it says the drag's start
     * and cancel that Android says from the view. Once the drag ends its Cancel goes; a drop that something took says
     * no cancel, and a Cancel that reaches no drag goes when taken. Android's own `View` and `ViewRootImpl` begin the drag and handle its events, which the test
     * sends as the window manager would, over Robolectric's window session.
     */
    @Test @Config(sdk = [33], shadows = [Acts::class]) fun aServicesDragIsCancelledFromTheNodeThatAskedForIt() {
        val activity = org.robolectric.Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
        val manager = activity.getSystemService(android.view.accessibility.AccessibilityManager::class.java)
        org.robolectric.Shadows.shadowOf(manager).setEnabled(true)
        val root = Root(activity).also { activity.setContentView(it); it.accessible = true }
        root.access.told(Access.Told(statement(listOf(Said(1, 0, Access.GROUP, "Ochre dunes", flags = Access.DRAG), Said(2, 0, Access.GROUP, "Kelp", flags = Access.DRAG)))))
        val start = android.R.id.accessibilityActionDragStart
        val cancel = android.R.id.accessibilityActionDragCancel
        val actions = { id: Int -> root.access.provider.createAccessibilityNodeInfo(id)!!.actionList.map { it.id } }
        val clip = android.content.ClipData.newPlainText("", "Ochre dunes")
        val sent = { org.robolectric.Shadows.shadowOf(manager).sentAccessibilityEvents.filter { it.eventType == android.view.accessibility.AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED } }
        val said = { change: Int -> sent().filter { it.contentChangeTypes and change != 0 }.map { it.text.joinToString() } }
        fun send(action: Int, result: Boolean = false, queued: Boolean = false) {
            val window = activity.window.decorView.javaClass.getMethod("getViewRootImpl").invoke(activity.window.decorView)
            window.javaClass.getMethod("dispatchDragEvent", android.view.DragEvent::class.java).invoke(window,
                org.robolectric.shadows.DragEventBuilder.newBuilder().setAction(action).setResult(result).setClipDescription(clip.description.takeIf { action == android.view.DragEvent.ACTION_DRAG_STARTED }).build())
            if (!queued) org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
        }

        org.robolectric.Shadows.shadowOf(manager).setEnabled(false)
        assertFalse("no service, no drag", root.access.drag(1, clip, DragOut.flags(true, 33), DragOut.Lift(1, root.context)))
        org.robolectric.Shadows.shadowOf(manager).setEnabled(true)
        Acts.began.clear()
        assertTrue(root.access.drag(1, clip, DragOut.flags(true, 33), DragOut.Lift(1, root.context)))
        assertEquals("the lift begun is told", listOf(1), Acts.began)
        assertSame(clip, org.robolectric.shadows.ShadowWindowManagerGlobal.getLastDragClipData())
        assertFalse("the window has heard no start yet", root.dragging)
        assertTrue(cancel in actions(1) && start in actions(1))
        assertTrue(start in actions(2) && cancel !in actions(2))
        assertTrue("Android's own Cancel on the view", cancel in actions(android.view.accessibility.AccessibilityNodeProvider.HOST_VIEW_ID))
        send(android.view.DragEvent.ACTION_DRAG_STARTED)
        assertTrue("the window heard the start, and waits for the end", root.dragging)
        assertEquals(listOf("Ochre dunes"), said(android.view.accessibility.AccessibilityEvent.CONTENT_CHANGE_TYPE_DRAG_STARTED))
        // The node keeps the drag's Cancel when it no longer drags.
        val dunes = { flags: Int -> root.access.told(Access.Told(statement(listOf(Said(1, 0, Access.GROUP, "Ochre dunes", flags = flags), Said(2, 0, Access.GROUP, "Kelp", flags = Access.DRAG))))) }
        dunes(0)
        assertTrue(cancel in actions(1))
        dunes(Access.DRAG)
        assertFalse(root.access.provider.performAction(2, cancel, null))
        assertTrue("the view's Cancel took it", root.access.provider.performAction(1, cancel, null))
        send(android.view.DragEvent.ACTION_DRAG_ENDED)
        assertEquals(listOf("Ochre dunes"), said(android.view.accessibility.AccessibilityEvent.CONTENT_CHANGE_TYPE_DRAG_CANCELLED))
        assertTrue(start in actions(1) && cancel !in actions(1))
        assertFalse(cancel in actions(android.view.accessibility.AccessibilityNodeProvider.HOST_VIEW_ID))
        assertFalse("the window heard the end", root.dragging)
        assertNull("the root took no drop and offers none", root.createAccessibilityNodeInfo().actionList.firstOrNull { it.id == android.R.id.accessibilityActionDragDrop })

        assertTrue(root.access.drag(2, clip, DragOut.flags(true, 33), DragOut.Lift(1, root.context)))
        send(android.view.DragEvent.ACTION_DRAG_STARTED)
        send(android.view.DragEvent.ACTION_DRAG_ENDED, result = true)
        assertEquals(listOf("Ochre dunes"), said(android.view.accessibility.AccessibilityEvent.CONTENT_CHANGE_TYPE_DRAG_CANCELLED))
        assertTrue(start in actions(2) && cancel !in actions(2))
        assertFalse("no node that drags stands for exact2's node 3", root.access.drag(3, clip, DragOut.flags(true, 33), DragOut.Lift(1, root.context)))

        // While the window has heard a drag start and not its end, a Start is refused before exact2 is asked.
        Acts.asked.clear()
        send(android.view.DragEvent.ACTION_DRAG_STARTED)
        assertFalse(root.access.provider.performAction(1, start, null))
        assertEquals(listOf<Pair<Int, Int>>(), Acts.asked)
        send(android.view.DragEvent.ACTION_DRAG_ENDED, result = true)

        // A known limit: a drag whose start and end both wait in the window's queue is one the root has not heard of,
        // so a service's drag begins, and that end, handled after, takes the new drag's hold and the view's mark, and
        // the node says the new drag was cancelled.
        send(android.view.DragEvent.ACTION_DRAG_STARTED, queued = true)
        send(android.view.DragEvent.ACTION_DRAG_ENDED, queued = true)
        assertTrue(root.access.drag(1, clip, DragOut.flags(true, 33), DragOut.Lift(1, root.context)))
        org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
        assertFalse(cancel in actions(android.view.accessibility.AccessibilityNodeProvider.HOST_VIEW_ID))
        assertTrue(cancel !in actions(1) && start in actions(1))
        assertEquals(listOf("Ochre dunes", "Ochre dunes"), said(android.view.accessibility.AccessibilityEvent.CONTENT_CHANGE_TYPE_DRAG_CANCELLED))

        // A finger down in the window takes the node's Cancel: a hosted view's drag it begins may share the hold.
        assertTrue(root.access.drag(2, clip, DragOut.flags(true, 33), DragOut.Lift(1, root.context)))
        assertTrue(cancel in actions(2))
        root.access.touched()
        assertTrue(cancel !in actions(2) && start in actions(2))
        send(android.view.DragEvent.ACTION_DRAG_STARTED)
        send(android.view.DragEvent.ACTION_DRAG_ENDED)
        assertEquals("the node still says what became of its drag", listOf("Ochre dunes", "Ochre dunes", "Kelp"), said(android.view.accessibility.AccessibilityEvent.CONTENT_CHANGE_TYPE_DRAG_CANCELLED))

        // Another drag's end, heard after this one began, takes the window's hold on it and leaves the view's mark: the
        // node's Cancel reaches nothing, and goes when taken.
        assertTrue(root.access.drag(1, clip, DragOut.flags(true, 33), DragOut.Lift(1, root.context)))
        val attach = android.view.View::class.java.getDeclaredField("mAttachInfo").apply { isAccessible = true }.get(root)
        attach.javaClass.getDeclaredField("mDragToken").apply { isAccessible = true }.set(attach, null)
        assertTrue(cancel in actions(1))
        assertFalse(root.access.provider.performAction(1, cancel, null))
        assertTrue(cancel !in actions(1) && start in actions(1))
    }

    /** A polite region whose own text changes is listed twice by the presenter, for its text and as spoken: TalkBack
     * is sent one change from it, and a region whose child's text changes still speaks from the region. */
    @Test @Config(sdk = [33]) fun aLiveRegionsChangeIsSentOnce() {
        val activity = org.robolectric.Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
        val manager = activity.getSystemService(android.view.accessibility.AccessibilityManager::class.java)
        org.robolectric.Shadows.shadowOf(manager).setEnabled(true)
        val root = Root(activity).also { activity.setContentView(it); it.accessible = true }
        val text = 1 shl 1; val live = 1 shl 4 // presenter::access::change::TEXT and LIVE
        fun nodes(status: String, boxed: String) = listOf(
            Said(1, 0, Access.TEXT, status, flags = Access.POLITE),
            Said(2, 0, Access.GROUP, flags = Access.POLITE), Said(3, 2, Access.TEXT, boxed))
        root.access.told(Access.Told(statement(nodes("1 selected", "Boxed 1"))))
        val shadow = org.robolectric.Shadows.shadowOf(manager)
        val before = shadow.sentAccessibilityEvents.size
        root.access.told(Access.Told(statement(nodes("2 selected", "Boxed 2"),
            listOf(1, text, 0, 0, 3, text, 0, 0, 1, live, 0, 0, 2, live, 0, 0))))
        val sent = shadow.sentAccessibilityEvents.drop(before)
            .filter { it.eventType == android.view.accessibility.AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED }
        assertEquals("one change from the region whose text changed", 1, sent.count { it.text.joinToString() == "2 selected" })
        assertEquals("the child's change, and one from its region", listOf("Boxed 2", ""),
            sent.filter { it.text.joinToString() != "2 selected" }.map { it.text.joinToString() })
    }

    @Test fun focusableFlagMapsToAccessibilityNodeFocusable() {
        val access = told(listOf(
            Said(1, 0, Access.GROUP, "Focusable panel", flags = Access.FOCUSABLE),
            Said(2, 0, Access.GROUP, "Plain panel", flags = 0),
        ))
        assertTrue(access.provider.createAccessibilityNodeInfo(1)!!.isFocusable)
        assertFalse(access.provider.createAccessibilityNodeInfo(2)!!.isFocusable)
    }

    /** Query [view] (and [virtualId]) through Android's real `AccessibilityInteractionController` with `FLAG_REPORT_VIEW_IDS` on or off. */
    private fun queryNode(view: android.view.View, virtualId: Int, reportIds: Boolean, includeNotImportant: Boolean = false): AccessibilityNodeInfo? {
        AccessibilityNodeInfo(view) // Registers [view] in AccessibilityNodeIdManager, as walking from the window root does.
        val root = view.rootView
        val viewRoot = root.javaClass.getMethod("getViewRootImpl").invoke(root)
        val aic = viewRoot.javaClass.getMethod("getAccessibilityInteractionController").invoke(viewRoot)
        val viewId = android.view.View::class.java.getMethod("getAccessibilityViewId").invoke(view) as Int
        val nodeId = AccessibilityNodeInfo::class.java
            .getMethod("makeNodeId", Int::class.javaPrimitiveType, Int::class.javaPrimitiveType)
            .invoke(null, viewId, virtualId) as Long
        val flag = runCatching { AccessibilityNodeInfo::class.java.getField("FLAG_SERVICE_REQUESTS_REPORT_VIEW_IDS").getInt(null) }
            .getOrElse { AccessibilityNodeInfo::class.java.getField("FLAG_REPORT_VIEW_IDS").getInt(null) }
        val notImportant = runCatching { AccessibilityNodeInfo::class.java.getField("FLAG_SERVICE_REQUESTS_INCLUDE_NOT_IMPORTANT_VIEWS").getInt(null) }
            .getOrElse { AccessibilityNodeInfo::class.java.getField("FLAG_INCLUDE_NOT_IMPORTANT_VIEWS").getInt(null) }
        val cbClass = Class.forName("android.view.accessibility.IAccessibilityInteractionConnectionCallback")
        var result: AccessibilityNodeInfo? = null
        val cb = java.lang.reflect.Proxy.newProxyInstance(cbClass.classLoader, arrayOf(cbClass)) { _, m, args ->
            when (m.name) {
                "setFindAccessibilityNodeInfoResult" -> result = args[0] as AccessibilityNodeInfo?
                "setFindAccessibilityNodeInfosResult" -> @Suppress("UNCHECKED_CAST") {
                    result = (args[0] as? List<AccessibilityNodeInfo>)?.firstOrNull()
                }
            }
            null
        }
        val method = aic.javaClass.methods.single { it.name == "findAccessibilityNodeInfoByAccessibilityIdClientThread" }
        val args = arrayOfNulls<Any>(method.parameterCount)
        args[0] = nodeId; args[2] = 1; args[3] = cb
        args[4] = (if (reportIds) flag else 0) or (if (includeNotImportant) notImportant else 0)
        args[5] = 0; args[6] = 0L
        method.invoke(aic, *args)
        org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
        return result
    }

    @Test @Config(sdk = [34]) @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE) fun testIdIsViewIdResourceName() {
        val activity = org.robolectric.Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
        val pkg = activity.packageName
        val manager = activity.getSystemService(android.view.accessibility.AccessibilityManager::class.java)
        val shadow = org.robolectric.Shadows.shadowOf(manager).apply { setEnabled(true) }
        val root = Root(activity).also { activity.setContentView(it); it.accessible = true }
        val fields = Fields(activity).also { root.addView(it); root.access.fields = it }
        fields.told(FieldsTest.statement(listOf(
            FieldsTest.Companion.Told(6, 0f, 0f, 200f, 48f, 1, value = ""),
            FieldsTest.Companion.Told(7, 0f, 50f, 200f, 48f, 1, value = ""),
        )))
        val field6 = fields.text(6)!!
        val field7 = fields.text(7)!!
        val media = android.view.View(activity).apply { isFocusable = true }.also { root.addView(it) }
        val natives = Natives(activity, { java.io.File(".") }, emptyMap()).also { root.addView(it) }
        root.access.controller = { if (it == 5) media else null }
        root.access.others = { listOfNotNull(natives.takeIf { it.childCount > 0 }) }
        val decor = activity.window.decorView
        val exact = android.view.View.MeasureSpec.EXACTLY
        decor.measure(android.view.View.MeasureSpec.makeMeasureSpec(400, exact), android.view.View.MeasureSpec.makeMeasureSpec(600, exact))
        decor.layout(0, 0, 400, 600)
        // Give the Robolectric window a visible state and real accessibility window id so Android's
        // AccessibilityInteractionController and AccessibilityCache exercise the real query/eviction paths.
        val attach = android.view.View::class.java.getDeclaredField("mAttachInfo").apply { isAccessible = true }.get(root)
        attach.javaClass.getDeclaredField("mWindowVisibility").apply { isAccessible = true }.setInt(attach, android.view.View.VISIBLE)
        attach.javaClass.getDeclaredField("mAccessibilityWindowId").apply { isAccessible = true }.setInt(attach, 7)

        root.access.told(Access.Told(statement(listOf(
            Said(1, 0, Access.BUTTON, "Save", flags = Access.CLICK, hint = "Saves draft", testId = "save"),
            Said(2, 0, Access.BUTTON, "Cancel", flags = Access.CLICK, hint = "Discards draft"),
            Said(3, 0, Access.BUTTON, "Save draft", flags = Access.CLICK, testId = "save draft"),
            Said(4, 0, Access.BUTTON, "Nested", flags = Access.CLICK, testId = "nav/save"),
            Said(5, 0, Access.MEDIA, "Clip", testId = "clip-player"),
            Said(6, 0, Access.FIELD, "Email", testId = "email-field"),
            Said(7, 0, Access.FIELD, "Name"),
            Said(0x7fff_0001, 0, Access.UP, "", flags = Access.CLICK, testId = "back"),
        ))))

        // Without FLAG_REPORT_VIEW_IDS, custom provider and hosted controls report no viewIdResourceName.
        assertNull(queryNode(root, 1, reportIds = false)!!.viewIdResourceName)
        assertNull(queryNode(root, 0x7fff_0001, reportIds = false)!!.viewIdResourceName)
        assertNull(queryNode(media, Access.HOST, reportIds = false)!!.viewIdResourceName)
        assertNull(queryNode(field6, Access.HOST, reportIds = false)!!.viewIdResourceName)

        // With FLAG_REPORT_VIEW_IDS, nodes report <package>:id/<testId>; unset nodes report null.
        val saved = queryNode(root, 1, reportIds = true)!!
        assertEquals("$pkg:id/save", saved.viewIdResourceName)
        assertEquals("Save", saved.text)
        assertEquals("android.widget.Button", saved.className)
        assertEquals("Saves draft", saved.tooltipText)
        assertNull(saved.contentDescription)

        val plain = queryNode(root, 2, reportIds = true)!!
        assertNull(plain.viewIdResourceName)
        assertEquals("Cancel", plain.text)
        assertEquals("Discards draft", plain.tooltipText)

        val up = queryNode(root, 0x7fff_0001, reportIds = true)!!
        assertEquals("$pkg:id/back", up.viewIdResourceName)
        assertEquals("android.widget.ImageButton", up.className)
        assertEquals("Navigate up", up.contentDescription)

        // Android's setViewIdResourceName stores strings verbatim without resource-name validation.
        assertEquals("$pkg:id/save draft", queryNode(root, 3, reportIds = true)!!.viewIdResourceName)
        assertEquals("$pkg:id/nav/save", queryNode(root, 4, reportIds = true)!!.viewIdResourceName)

        // Hosted media controllers and text fields expose the same viewIdResourceName through Access.Stand.
        val mediaInfo = queryNode(media, Access.HOST, reportIds = true)!!
        assertEquals("$pkg:id/clip-player", mediaInfo.viewIdResourceName)
        assertEquals("Clip", mediaInfo.contentDescription)
        val emailInfo = queryNode(field6, Access.HOST, reportIds = true)!!
        assertEquals("$pkg:id/email-field", emailInfo.viewIdResourceName)
        assertEquals("Email", emailInfo.hintText)
        val nameInfo = queryNode(field7, Access.HOST, reportIds = true)!!
        assertNull(nameInfo.viewIdResourceName)
        assertEquals("Name", nameInfo.hintText)

        // Changing or clearing testId sends TYPE_WINDOW_CONTENT_CHANGED (UNDEFINED) to evict Android's AccessibilityCache
        // without marking text or state changed.
        val cacheClass = Class.forName("android.view.accessibility.AccessibilityCache")
        val refresherClass = Class.forName("android.view.accessibility.AccessibilityCache\$AccessibilityNodeRefresher")
        val cache = cacheClass.getConstructor(refresherClass).newInstance(refresherClass.getConstructor().newInstance())
        val cacheAddMethod = cacheClass.getMethod("add", AccessibilityNodeInfo::class.java)
        val sealNode = AccessibilityNodeInfo::class.java.getMethod("setSealed", Boolean::class.javaPrimitiveType)
        val cacheAdd: (AccessibilityNodeInfo) -> Unit = { n ->
            sealNode.invoke(n, true)
            cacheAddMethod.invoke(cache, n)
        }
        val cacheGet = cacheClass.getMethod("getNode", Int::class.javaPrimitiveType, Long::class.javaPrimitiveType)
        val cacheEventMethod = cacheClass.getMethod("onAccessibilityEvent", android.view.accessibility.AccessibilityEvent::class.java)
        val sealEvent = android.view.accessibility.AccessibilityEvent::class.java.getMethod("setSealed", Boolean::class.javaPrimitiveType)
        val deliverEvent: (android.view.accessibility.AccessibilityEvent) -> Unit = { e ->
            sealEvent.invoke(e, true)
            cacheEventMethod.invoke(cache, e)
        }
        val sourceIdOf = AccessibilityNodeInfo::class.java.getMethod("getSourceNodeId")
        val eventSourceIdOf = android.view.accessibility.AccessibilityRecord::class.java.getMethod("getSourceNodeId")
        val makeNodeId = AccessibilityNodeInfo::class.java.getMethod("makeNodeId", Int::class.javaPrimitiveType, Int::class.javaPrimitiveType)
        val rootViewId = android.view.View::class.java.getMethod("getAccessibilityViewId").invoke(root) as Int
        val virtualSource = { id: Int -> makeNodeId.invoke(null, rootViewId, id) as Long }
        val buttonSource = sourceIdOf.invoke(saved) as Long
        cacheAdd(saved)
        assertEquals("$pkg:id/save", (cacheGet.invoke(cache, 7, buttonSource) as AccessibilityNodeInfo).viewIdResourceName)

        val textChange = 1 shl 1 // presenter::access::change::TEXT
        val testIdChange = 1 shl 5 // presenter::access::change::TEST_ID
        val textContentTypes = android.view.accessibility.AccessibilityEvent.CONTENT_CHANGE_TYPE_TEXT or
            android.view.accessibility.AccessibilityEvent.CONTENT_CHANGE_TYPE_CONTENT_DESCRIPTION

        // Ordinary aria-label updates on hosted text fields and media controllers preserve the virtual source
        // and text payload even when no testId is set.
        val beforeFieldLabel = shadow.sentAccessibilityEvents.size
        root.access.told(Access.Told(statement(
            listOf(
                Said(1, 0, Access.BUTTON, "Save", flags = Access.CLICK, testId = "save"),
                Said(5, 0, Access.MEDIA, "Clip", testId = "clip-player"),
                Said(6, 0, Access.FIELD, "Email", testId = "email-field"),
                Said(7, 0, Access.FIELD, "Full name"),
            ),
            changes = listOf(7, textChange, 0, 0),
        )))
        val fieldLabelEvents = shadow.sentAccessibilityEvents.drop(beforeFieldLabel)
        assertEquals(1, fieldLabelEvents.size)
        assertEquals(android.view.accessibility.AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED, fieldLabelEvents[0].eventType)
        assertEquals(textContentTypes, fieldLabelEvents[0].contentChangeTypes)
        assertEquals(virtualSource(7), eventSourceIdOf.invoke(fieldLabelEvents[0]))
        assertEquals(listOf("Full name"), fieldLabelEvents[0].text.map { it.toString() })

        val beforeMediaLabel = shadow.sentAccessibilityEvents.size
        root.access.told(Access.Told(statement(
            listOf(
                Said(1, 0, Access.BUTTON, "Save", flags = Access.CLICK, testId = "save"),
                Said(5, 0, Access.MEDIA, "Intro clip"),
                Said(6, 0, Access.FIELD, "Email", testId = "email-field"),
                Said(7, 0, Access.FIELD, "Full name"),
            ),
            changes = listOf(5, textChange, 0, 0),
        )))
        val mediaLabelEvents = shadow.sentAccessibilityEvents.drop(beforeMediaLabel)
        assertEquals(1, mediaLabelEvents.size)
        assertEquals(android.view.accessibility.AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED, mediaLabelEvents[0].eventType)
        assertEquals(textContentTypes, mediaLabelEvents[0].contentChangeTypes)
        assertEquals(virtualSource(5), eventSourceIdOf.invoke(mediaLabelEvents[0]))
        assertEquals(listOf("Intro clip"), mediaLabelEvents[0].text.map { it.toString() })

        val beforeRename = shadow.sentAccessibilityEvents.size
        root.access.told(Access.Told(statement(
            listOf(
                Said(1, 0, Access.BUTTON, "Save", flags = Access.CLICK, testId = "save-now"),
                Said(5, 0, Access.MEDIA, "Intro clip"),
                Said(6, 0, Access.FIELD, "Email", testId = "email-field"),
            ),
            changes = listOf(1, testIdChange, 0, 0),
        )))
        val renameEvents = shadow.sentAccessibilityEvents.drop(beforeRename)
        assertEquals(1, renameEvents.size)
        assertEquals(android.view.accessibility.AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED, renameEvents[0].eventType)
        assertEquals(android.view.accessibility.AccessibilityEvent.CONTENT_CHANGE_TYPE_UNDEFINED, renameEvents[0].contentChangeTypes)
        renameEvents.forEach(deliverEvent)
        assertNull("cached button evicted after testId rename", cacheGet.invoke(cache, 7, buttonSource))
        val renamed = queryNode(root, 1, reportIds = true)!!
        assertEquals("$pkg:id/save-now", renamed.viewIdResourceName)
        cacheAdd(renamed)

        val beforeClear = shadow.sentAccessibilityEvents.size
        root.access.told(Access.Told(statement(
            listOf(
                Said(1, 0, Access.BUTTON, "Save", flags = Access.CLICK),
                Said(5, 0, Access.MEDIA, "Intro clip"),
                Said(6, 0, Access.FIELD, "Email", testId = "email-field"),
            ),
            changes = listOf(1, testIdChange, 0, 0),
        )))
        val clearEvents = shadow.sentAccessibilityEvents.drop(beforeClear)
        assertEquals(1, clearEvents.size)
        assertEquals(android.view.accessibility.AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED, clearEvents[0].eventType)
        assertEquals(android.view.accessibility.AccessibilityEvent.CONTENT_CHANGE_TYPE_UNDEFINED, clearEvents[0].contentChangeTypes)
        clearEvents.forEach(deliverEvent)
        assertNull("cached button evicted after testId clear", cacheGet.invoke(cache, 7, buttonSource))
        val cleared = queryNode(root, 1, reportIds = true)!!
        assertNull(cleared.viewIdResourceName)
        cacheAdd(cleared)

        // Combined label + testId change on a virtual node sends one content event and updates cache.
        val beforeButtonBoth = shadow.sentAccessibilityEvents.size
        root.access.told(Access.Told(statement(
            listOf(
                Said(1, 0, Access.BUTTON, "Save all", flags = Access.CLICK, testId = "save-all"),
                Said(5, 0, Access.MEDIA, "Intro clip"),
                Said(6, 0, Access.FIELD, "Email", testId = "email-field"),
            ),
            changes = listOf(1, textChange or testIdChange, 0, 0),
        )))
        val buttonBothEvents = shadow.sentAccessibilityEvents.drop(beforeButtonBoth)
        assertEquals(1, buttonBothEvents.size)
        assertEquals(textContentTypes, buttonBothEvents[0].contentChangeTypes)
        assertEquals(listOf("Save all"), buttonBothEvents[0].text.map { it.toString() })
        buttonBothEvents.forEach(deliverEvent)
        assertNull("cached button evicted after combined text+testId change", cacheGet.invoke(cache, 7, buttonSource))
        assertEquals("$pkg:id/save-all", queryNode(root, 1, reportIds = true)!!.viewIdResourceName)

        // Updating testId on a hosted media controller invalidates the controller view itself in AccessibilityCache.
        val mediaSource = sourceIdOf.invoke(mediaInfo) as Long
        cacheAdd(mediaInfo)
        val beforeMediaRename = shadow.sentAccessibilityEvents.size
        root.access.told(Access.Told(statement(
            listOf(
                Said(5, 0, Access.MEDIA, "Intro clip", testId = "clip-player-2"),
                Said(6, 0, Access.FIELD, "Email", testId = "email-field"),
            ),
            changes = listOf(5, testIdChange, 0, 0),
        )))
        val mediaEvents = shadow.sentAccessibilityEvents.drop(beforeMediaRename)
        assertEquals(1, mediaEvents.size)
        assertEquals(android.view.accessibility.AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED, mediaEvents[0].eventType)
        assertEquals(android.view.accessibility.AccessibilityEvent.CONTENT_CHANGE_TYPE_UNDEFINED, mediaEvents[0].contentChangeTypes)
        assertEquals(mediaSource, eventSourceIdOf.invoke(mediaEvents[0]))
        mediaEvents.forEach(deliverEvent)
        assertNull("cached media controller evicted after testId change", cacheGet.invoke(cache, 7, mediaSource))
        val mediaRenamed = queryNode(media, Access.HOST, reportIds = true)!!
        assertEquals("$pkg:id/clip-player-2", mediaRenamed.viewIdResourceName)
        cacheAdd(mediaRenamed)

        // Combined aria-label + testId update on a hosted media controller preserves the label event and evicts the controller.
        val beforeMediaBoth = shadow.sentAccessibilityEvents.size
        root.access.told(Access.Told(statement(
            listOf(
                Said(5, 0, Access.MEDIA, "Featured clip", testId = "featured-clip"),
                Said(6, 0, Access.FIELD, "Email", testId = "email-field"),
            ),
            changes = listOf(5, textChange or testIdChange, 0, 0),
        )))
        val mediaBothEvents = shadow.sentAccessibilityEvents.drop(beforeMediaBoth)
        assertEquals(2, mediaBothEvents.size)
        assertEquals(textContentTypes, mediaBothEvents[0].contentChangeTypes)
        assertEquals(virtualSource(5), eventSourceIdOf.invoke(mediaBothEvents[0]))
        assertEquals(listOf("Featured clip"), mediaBothEvents[0].text.map { it.toString() })
        assertEquals(android.view.accessibility.AccessibilityEvent.CONTENT_CHANGE_TYPE_UNDEFINED, mediaBothEvents[1].contentChangeTypes)
        assertEquals(mediaSource, eventSourceIdOf.invoke(mediaBothEvents[1]))
        mediaBothEvents.forEach(deliverEvent)
        assertNull("cached media controller evicted after combined label+testId change", cacheGet.invoke(cache, 7, mediaSource))
        val mediaFeatured = queryNode(media, Access.HOST, reportIds = true)!!
        assertEquals("$pkg:id/featured-clip", mediaFeatured.viewIdResourceName)
        assertEquals("Featured clip", mediaFeatured.contentDescription)

        // Updating testId on a hosted text field invalidates the EditText itself in AccessibilityCache.
        val fieldSource = sourceIdOf.invoke(emailInfo) as Long
        cacheAdd(emailInfo)
        val beforeFieldRename = shadow.sentAccessibilityEvents.size
        root.access.told(Access.Told(statement(
            listOf(
                Said(5, 0, Access.MEDIA, "Intro clip", testId = "clip-player-2"),
                Said(6, 0, Access.FIELD, "Email", testId = "email-field-2"),
            ),
            changes = listOf(6, testIdChange, 0, 0),
        )))
        val fieldRenameEvents = shadow.sentAccessibilityEvents.drop(beforeFieldRename)
        assertEquals(1, fieldRenameEvents.size)
        assertEquals(android.view.accessibility.AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED, fieldRenameEvents[0].eventType)
        assertEquals(android.view.accessibility.AccessibilityEvent.CONTENT_CHANGE_TYPE_UNDEFINED, fieldRenameEvents[0].contentChangeTypes)
        assertEquals(fieldSource, eventSourceIdOf.invoke(fieldRenameEvents[0]))
        fieldRenameEvents.forEach(deliverEvent)
        assertNull("cached field evicted after testId change", cacheGet.invoke(cache, 7, fieldSource))
        val emailRenamed = queryNode(field6, Access.HOST, reportIds = true)!!
        assertEquals("$pkg:id/email-field-2", emailRenamed.viewIdResourceName)
        cacheAdd(emailRenamed)

        // Combined aria-label + testId update on a hosted text field preserves the label event and evicts the EditText.
        val beforeFieldBoth = shadow.sentAccessibilityEvents.size
        root.access.told(Access.Told(statement(
            listOf(
                Said(5, 0, Access.MEDIA, "Intro clip", testId = "clip-player-2"),
                Said(6, 0, Access.FIELD, "Work email", testId = "work-email"),
            ),
            changes = listOf(6, textChange or testIdChange, 0, 0),
        )))
        val fieldBothEvents = shadow.sentAccessibilityEvents.drop(beforeFieldBoth)
        assertEquals(2, fieldBothEvents.size)
        assertEquals(textContentTypes, fieldBothEvents[0].contentChangeTypes)
        assertEquals(virtualSource(6), eventSourceIdOf.invoke(fieldBothEvents[0]))
        assertEquals(listOf("Work email"), fieldBothEvents[0].text.map { it.toString() })
        assertEquals(android.view.accessibility.AccessibilityEvent.CONTENT_CHANGE_TYPE_UNDEFINED, fieldBothEvents[1].contentChangeTypes)
        assertEquals(fieldSource, eventSourceIdOf.invoke(fieldBothEvents[1]))
        fieldBothEvents.forEach(deliverEvent)
        assertNull("cached field evicted after combined label+testId change", cacheGet.invoke(cache, 7, fieldSource))
        val workEmail = queryNode(field6, Access.HOST, reportIds = true)!!
        assertEquals("$pkg:id/work-email", workEmail.viewIdResourceName)
        assertEquals("Work email", workEmail.hintText)

        // A virtual button with a decorative FrameLayout hatch keeps its viewIdResourceName when queried with FLAG_REPORT_VIEW_IDS.
        lateinit var decorativeHatch: android.widget.FrameLayout
        natives.hatched = { _, ctx -> android.widget.FrameLayout(ctx).also { decorativeHatch = it } }
        natives.ensure(1, 5, 100, 40, """{"gen":1}""", 0)
        root.access.told(Access.Told(statement(listOf(
            Said(1, 0, Access.BUTTON, "Save", flags = Access.CLICK, testId = "save"),
        ))))
        assertEquals("$pkg:id/save", queryNode(root, 1, reportIds = true)!!.viewIdResourceName)
        assertNull(queryNode(decorativeHatch, Access.HOST, reportIds = true))
        assertNull(queryNode(decorativeHatch, Access.HOST, reportIds = true, includeNotImportant = true)!!.viewIdResourceName)

        // A PopupWindow surface (no android.R.id.content in its rootView) still gates viewIdResourceName on FLAG_REPORT_VIEW_IDS.
        val pane = Pane(activity, HashMap(), { _, _, _, _ -> }, null)
        pane.access = Access(pane).also {
            it.told(Access.Told(statement(listOf(Said(1, 0, Access.OPTION, "Soup", flags = Access.CLICK, testId = "opt-soup")))))
        }
        val popup = android.widget.PopupWindow(pane, 200, 100).apply { showAtLocation(root, android.view.Gravity.TOP, 0, 0) }
        try {
            org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
            val paneAttach = android.view.View::class.java.getDeclaredField("mAttachInfo").apply { isAccessible = true }.get(pane)
            paneAttach.javaClass.getDeclaredField("mWindowVisibility").apply { isAccessible = true }.setInt(paneAttach, android.view.View.VISIBLE)
            assertNull(pane.rootView.findViewById<android.view.View>(android.R.id.content))
            assertNull(queryNode(pane, 1, reportIds = false)!!.viewIdResourceName)
            assertEquals("$pkg:id/opt-soup", queryNode(pane, 1, reportIds = true)!!.viewIdResourceName)
            assertEquals(android.view.View.NO_ID, pane.id)
        } finally {
            popup.dismiss()
        }
    }

    /** `tree --ax` holds a control to a name, not a container: a labelled dialog's unnamed scroller is no control,
     * while a range that steps by the same scroll actions is one. */
    @Test fun aScrollerIsNoControlButASteppingRangeIs() {
        val access = told(listOf(
            Said(1, 0, Access.GROUP, "Settings"),
            Said(2, 1, Access.SCROLLER, flags = Access.FORWARD or Access.BACKWARD),
            Said(3, 2, Access.SLIDER, flags = Access.RANGE or Access.FORWARD or Access.BACKWARD, range = listOf(0f, 10f, 5f)),
            Said(4, 2, Access.PROGRESS, "Upload", flags = Access.RANGE, range = listOf(0f, 1f, 0.5f)),
        ))
        val elements = axReply(access, 500, surface = false).getJSONArray("elements")
        val interactive = (0 until elements.length()).associate { k ->
            elements.getJSONObject(k).let { it.getInt("id") to it.getBoolean("interactive") }
        }
        assertEquals(mapOf(1 to false, 2 to false, 3 to true, 4 to false), interactive)
    }

    @Test @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    fun axReplyReportsOnlyVisibleOmittedHostedViews() {
        val ctx = RuntimeEnvironment.getApplication()
        val module = object : NativeModule {
            override fun create(context: android.content.Context, props: org.json.JSONObject): android.view.View =
                android.view.View(context).apply { contentDescription = "Map" }
            override fun update(view: android.view.View, props: org.json.JSONObject) {}
        }
        val host = FrameLayout(ctx)
        val natives = Natives(ctx, { java.io.File(".") }, mapOf("map-view" to module)).apply { lazy = true }
        host.addView(natives)
        natives.hatched = { id, c ->
            when (id) {
                41 -> android.widget.Button(c).apply { text = "Go"; isClickable = true; visibility = android.view.View.INVISIBLE }
                42 -> android.widget.Button(c).apply { text = "Go"; isClickable = true; importantForAccessibility = android.view.View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS }
                // Plain AUTO noninteractive leaf/container, NO leaf without provider, and NO container with only hidden/unimportant leaves expose nothing.
                44 -> android.view.View(c).apply { importantForAccessibility = android.view.View.IMPORTANT_FOR_ACCESSIBILITY_NO }
                45 -> FrameLayout(c).apply {
                    importantForAccessibility = android.view.View.IMPORTANT_FOR_ACCESSIBILITY_NO
                    addView(android.widget.Button(c).apply { text = "Go"; isClickable = true; visibility = android.view.View.GONE })
                    addView(android.view.View(c))
                }
                47 -> android.view.View(c)
                48 -> FrameLayout(c).apply { addView(android.view.View(c)) }
                // Container with NO holding an accessible child, and a NO leaf exposing virtual nodes via a provider, are still omitted.
                43 -> FrameLayout(c).apply {
                    importantForAccessibility = android.view.View.IMPORTANT_FOR_ACCESSIBILITY_NO
                    addView(android.widget.Button(c).apply { text = "Go"; isClickable = true })
                }
                46 -> object : android.view.View(c) {
                    init { importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO }
                    private val virt = object : android.view.accessibility.AccessibilityNodeProvider() {}
                    override fun getAccessibilityNodeProvider() = virt
                }
                else -> android.widget.Button(c).apply { text = "Go"; isClickable = true }
            }
        }
        // Video (0), hidden/parked NativeView, invisible/NO_HIDE_DESCENDANTS Hatch, and non-exposing AUTO/NO Hatches are never omitted.
        natives.ensure(10, 0, 100, 100, """{"src":"a.mp4"}""", 0)
        natives.ensure(20, 2, 100, 100, """{"module":"map-view"}""", 0, hidden = true)
        natives.ensure(21, 2, 100, 100, """{"module":"map-view"}""", 5)
        natives.ensure(41, 5, 100, 100, """{"gen":1}""", 0)
        natives.ensure(42, 5, 100, 100, """{"gen":1}""", 0)
        natives.ensure(44, 5, 100, 100, """{"gen":1}""", 0)
        natives.ensure(45, 5, 100, 100, """{"gen":1}""", 0)
        natives.ensure(47, 5, 100, 100, """{"gen":1}""", 0)
        natives.ensure(48, 5, 100, 100, """{"gen":1}""", 0)
        val access = Access(FrameLayout(ctx))
        access.told(Access.Told(statement(listOf(Said(1, 0, Access.BUTTON, "OK", flags = Access.CLICK)))))
        val clean = axReply(access, 500, surface = false, hosted = natives.hostedForAx())
        assertTrue(clean.getJSONObject("coverage").getBoolean("complete"))
        assertFalse(clean.getJSONObject("coverage").has("excluded"))
        assertFalse(clean.has("truncated"))

        // Huge container traversal is incremental and charges every getChildAt lookup against the 1,024 budget.
        val plainLeaf = android.view.View(ctx)
        var lookups = 0
        val huge = object : FrameLayout(ctx) {
            override fun getChildCount(): Int = 50_000
            override fun getChildAt(index: Int): android.view.View { lookups++; return plainLeaf }
        }
        assertTrue(viewExposedForAx(huge))
        assertEquals(1024, lookups)
        val exposedLeaf = android.widget.Button(ctx).apply { text = "Go"; isClickable = true }
        var hitLookups = 0
        val firstHit = object : FrameLayout(ctx) {
            override fun getChildCount(): Int = 50_000
            override fun getChildAt(index: Int): android.view.View { hitLookups++; return if (index == 0) exposedLeaf else plainLeaf }
        }
        assertTrue(viewExposedForAx(firstHit))
        assertEquals(1, hitLookups)

        // Visible NativeView (2), exposed Hatches (40, NO container with child 43, NO provider leaf 46), and WebView (1) mark coverage incomplete.
        natives.ensure(20, 2, 100, 100, """{"module":"map-view"}""", 0, hidden = false)
        natives.ensure(40, 5, 100, 100, """{"gen":1}""", 0)
        natives.ensure(43, 5, 100, 100, """{"gen":1}""", 0)
        natives.ensure(46, 5, 100, 100, """{"gen":1}""", 0)
        val mixed = natives.hostedForAx() + listOf(
            HostedAx(30, 1, """{"src":"https://embed.test/a"}""", null),
            HostedAx(31, 1, """{"src":"   "}""", null),
            HostedAx(50, 3, "{}", null),
        )
        val withHosted = axReply(access, 500, surface = false, hosted = mixed, hatchWord = { if (it == 40) "avatar" else null })
        val cov = withHosted.getJSONObject("coverage")
        assertFalse(cov.getBoolean("complete"))
        val excluded = cov.getJSONArray("excluded")
        assertEquals(6, excluded.length())
        assertEquals("native-view:map-view", excluded.getJSONObject(0).getString("root"))
        assertEquals(20, excluded.getJSONObject(0).getInt("id"))
        assertEquals("hosted native view is not read by tree --ax", excluded.getJSONObject(0).getString("reason"))
        assertEquals("hatch:avatar", excluded.getJSONObject(1).getString("root"))
        assertEquals(40, excluded.getJSONObject(1).getInt("id"))
        assertEquals("hosted hatch view is not read by tree --ax", excluded.getJSONObject(1).getString("reason"))
        assertEquals("hatch#43", excluded.getJSONObject(2).getString("root"))
        assertEquals(43, excluded.getJSONObject(2).getInt("id"))
        assertEquals("hatch#46", excluded.getJSONObject(3).getString("root"))
        assertEquals(46, excluded.getJSONObject(3).getInt("id"))
        assertEquals("https://embed.test/a", excluded.getJSONObject(4).getString("frame"))
        assertEquals(30, excluded.getJSONObject(4).getInt("id"))
        assertEquals("hosted WebView is not read by tree --ax", excluded.getJSONObject(4).getString("reason"))
        assertEquals("iframe#31", excluded.getJSONObject(5).getString("frame"))
        assertEquals(31, excluded.getJSONObject(5).getInt("id"))

        // An ancestor hiding descendants from accessibility excludes hosted views underneath too.
        host.importantForAccessibility = android.view.View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        assertEquals(emptyList<HostedAx>(), natives.hostedForAx())
        host.importantForAccessibility = android.view.View.IMPORTANT_FOR_ACCESSIBILITY_AUTO

        // Cap at 8 entries (`root` before `frame`), count `excludedMore`, and cut URLs > 200 chars in `truncated.fields`.
        val longUrl = "https://embed.test/" + "x".repeat(250)
        val many = (1..10).map { k -> HostedAx(100 + k, 1, """{"src":"$longUrl"}""", null) } + HostedAx(200, 2, "{}", "map-view")
        val capped = axReply(access, 500, surface = false, hosted = many)
        val capCov = capped.getJSONObject("coverage")
        assertFalse(capCov.getBoolean("complete"))
        assertEquals(8, capCov.getJSONArray("excluded").length())
        assertEquals(3, capCov.getInt("excludedMore"))
        assertEquals("native-view:map-view", capCov.getJSONArray("excluded").getJSONObject(0).getString("root"))
        assertEquals(200, capCov.getJSONArray("excluded").getJSONObject(0).getInt("id"))
        for (k in 1 until 8) {
            val frame = capCov.getJSONArray("excluded").getJSONObject(k).getString("frame")
            assertEquals(200, frame.length)
            assertTrue(frame.endsWith("\u2026"))
        }
        assertEquals(0, capped.getJSONObject("truncated").getInt("elements"))
        assertEquals(7, capped.getJSONObject("truncated").getInt("fields"))

        // Target scoping filters unrelated siblings before applying the 8-entry cap, keeping self/ancestor/descendant gaps.
        val treeNodes = org.json.JSONArray()
            .put(org.json.JSONObject().put("id", 1).put("parent", org.json.JSONObject.NULL))
            .put(org.json.JSONObject().put("id", 2).put("parent", 1))
            .put(org.json.JSONObject().put("id", 3).put("parent", 2))
        val nineSiblings = (100..108).map { sid ->
            treeNodes.put(org.json.JSONObject().put("id", sid).put("parent", 1))
            HostedAx(sid, 2, "{}", "map-view")
        }
        val scope = axTargetScope(org.json.JSONObject().put("nodes", treeNodes), 2)!!
        val scopedClean = axReply(access, 500, surface = false, hosted = nineSiblings, scope = scope)
        assertTrue(scopedClean.getJSONObject("coverage").getBoolean("complete"))
        assertFalse(scopedClean.getJSONObject("coverage").has("excluded"))
        assertFalse(scopedClean.getJSONObject("coverage").has("excludedMore"))
        val scopedDesc = axReply(access, 500, surface = false, hosted = nineSiblings + HostedAx(3, 2, "{}", "child-map"), scope = scope)
        assertFalse(scopedDesc.getJSONObject("coverage").getBoolean("complete"))
        assertEquals(1, scopedDesc.getJSONObject("coverage").getJSONArray("excluded").length())
        assertEquals(3, scopedDesc.getJSONObject("coverage").getJSONArray("excluded").getJSONObject(0).getInt("id"))
        assertFalse(scopedDesc.getJSONObject("coverage").has("excludedMore"))
        assertNull(axTargetScope(org.json.JSONObject().put("nodes", treeNodes), 999))
        val brokenNodes = org.json.JSONArray().put(org.json.JSONObject().put("id", 2).put("parent", 888))
        val brokenScope = axTargetScope(org.json.JSONObject().put("nodes", brokenNodes), 2)!!
        assertFalse(axReply(access, 500, surface = false, hosted = nineSiblings, scope = brokenScope).getJSONObject("coverage").getBoolean("complete"))

        // A front surface window omits the page window's hosted views.
        val surfAccess = Access(FrameLayout(ctx))
        surfAccess.told(Access.Told(statement(listOf(Said(1, 0, Access.BUTTON, "OK", flags = Access.CLICK)), surface = 4)))
        val surfaceReply = axReply(surfAccess, 500, surface = true, hosted = mixed)
        assertTrue(surfaceReply.getJSONObject("coverage").getBoolean("complete"))
        assertFalse(surfaceReply.getJSONObject("coverage").has("excluded"))
        assertEquals("surface window", surfaceReply.getJSONObject("coverage").getJSONArray("roots").getString(0))
        assertTrue(surfaceReply.getJSONObject("modal").getBoolean("present"))
        natives.destroyAll()
    }

    /** A hosted view clipped out of the page shows nowhere, and [NativeBounds] makes each of its nodes not visible to
     * the user: no service reaches it, so `tree --ax` leaves nothing of the screen unread for it. */
    @Test @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    fun aHostedViewClippedOutOfThePageLeavesNothingUnread() {
        val ctx = RuntimeEnvironment.getApplication()
        val module = object : NativeModule {
            override fun create(context: android.content.Context, props: org.json.JSONObject): android.view.View =
                android.widget.Button(context).apply { text = "Go" }
            override fun update(view: android.view.View, props: org.json.JSONObject) {}
        }
        val natives = Natives(ctx, { java.io.File(".") }, mapOf("map" to module))
        val graph = PaintedOrigins()
        natives.origins = graph
        natives.ensure(2, 2, 200, 100, """{"module":"map","props":"{}"}""", 0)
        natives.accessible(true)
        val page = android.graphics.RenderNode("page").apply { setPosition(0, 0, 1080, 2400) }
        graph.record(null, listOf(PaintedOrigins.Placement(page, 0f, 0f)))
        graph.record(page, listOf(PaintedOrigins.Placement(natives.node(2)!!, 0f, 0f)))
        natives.placeFrames()
        assertEquals(listOf(2), natives.hostedForAx().map { it.id })
        // A scroller's clip that leaves the view's box out: drawn nowhere.
        graph.record(page, listOf(PaintedOrigins.Placement(natives.node(2)!!, 0f, 0f, clip = android.graphics.Rect(0, 500, 1080, 900))))
        natives.placeFrames()
        assertEquals(emptyList<Int>(), natives.hostedForAx().map { it.id })
        natives.destroyAll()
    }

    @Test fun ariaMixedMultiselectableAndRoleDescriptionExposeOnAndroid() {
        val access = told(listOf(
            Said(1, 0, Access.CHECKBOX, "Select all", flags = Access.CHECKABLE or Access.MIXED),
            Said(2, 0, Access.LIST_BOX, "Fruits", flags = Access.MULTISELECTABLE),
            Said(3, 2, Access.OPTION, "Apple", set = 1 to 2),
            Said(4, 0, Access.GROUP, "Intro", roleDescription = "slide"),
        ))
        val cb = access.provider.createAccessibilityNodeInfo(1)!!
        assertTrue(cb.isCheckable)
        @Suppress("DEPRECATION") assertFalse(cb.isChecked)
        assertEquals("partially checked", cb.stateDescription?.toString())
        val lb = access.provider.createAccessibilityNodeInfo(2)!!
        assertEquals(AccessibilityNodeInfo.CollectionInfo.SELECTION_MODE_MULTIPLE, lb.collectionInfo.selectionMode)
        val sec = access.provider.createAccessibilityNodeInfo(4)!!
        assertEquals("slide", sec.extras.getCharSequence("AccessibilityNodeInfo.roleDescription")?.toString())
    }

    @Test fun authoredSetPositionsAndWindowedTableNumbersExposeOnAndroid() {
        val access = told(listOf(
            Said(1, 0, Access.TABLE, grid = listOf(0, 1000, 0, 2)),
            Said(2, 1, Access.ROW, grid = listOf(40, 1, 1, 2)),
            Said(3, 2, Access.ROW_HEADER, "Ember", grid = listOf(40, 2, 1, 1)),
            Said(4, 2, Access.CELL, "50", grid = listOf(40, 1, 2, 1)),
            Said(5, 0, Access.TABLE, grid = listOf(0, 0, 0, 2)),
            Said(6, 0, Access.LIST_BOX, "Fruits", set = 0 to 100),
            Said(7, 6, Access.OPTION, "Apple", set = 5 to 100, flags = Access.SELECTED),
            Said(8, 0, Access.LIST_BOX, "Stream", set = 0 to -1),
            Said(9, 8, Access.OPTION, "Live 3", set = 3 to -1),
            Said(10, 8, Access.OPTION, "Unknown", set = 0 to -1),
            Said(11, 0, Access.TABLIST, "Slides", set = 0 to 12),
            Said(12, 11, Access.TAB, "Slide 4", set = 4 to 12),
            Said(13, 0, Access.TABLIST, "Unsized", set = 0 to -1),
            Said(14, 13, Access.TAB, "Tab 7", set = 7 to -1),
            Said(15, 0, Access.GROUP, "Radios", set = 0 to 5),
            Said(16, 15, Access.RADIO, "Option 2", set = 2 to 5),
        ))
        val info = { id: Int -> access.provider.createAccessibilityNodeInfo(id)!! }

        val table = info(1).collectionInfo!!
        assertEquals(listOf(1000, 2), listOf(table.rowCount, table.columnCount))
        val ember = info(3).collectionItemInfo!!
        assertEquals(listOf(39, 2, 0, 1), listOf(ember.rowIndex, ember.rowSpan, ember.columnIndex, ember.columnSpan))
        assertTrue(info(3).isHeading)
        val fifty = info(4).collectionItemInfo!!
        assertEquals(listOf(39, 1, 1, 1), listOf(fifty.rowIndex, fifty.rowSpan, fifty.columnIndex, fifty.columnSpan))
        assertEquals(listOf(0, 2), info(5).collectionInfo!!.let { listOf(it.rowCount, it.columnCount) })

        assertEquals(listOf(100, 1), info(6).collectionInfo!!.let { listOf(it.rowCount, it.columnCount) })
        assertEquals(4, info(7).collectionItemInfo!!.rowIndex)
        assertEquals(listOf(-1, 1), info(8).collectionInfo!!.let { listOf(it.rowCount, it.columnCount) })
        assertEquals(2, info(9).collectionItemInfo!!.rowIndex)
        assertNull(info(10).collectionItemInfo)

        assertEquals(listOf(1, 12), info(11).collectionInfo!!.let { listOf(it.rowCount, it.columnCount) })
        assertEquals(3, info(12).collectionItemInfo!!.columnIndex)
        assertEquals(listOf(1, -1), info(13).collectionInfo!!.let { listOf(it.rowCount, it.columnCount) })
        assertEquals(6, info(14).collectionItemInfo!!.columnIndex)

        assertEquals(listOf(5, 1), info(15).collectionInfo!!.let { listOf(it.rowCount, it.columnCount) })
        assertEquals(1, info(16).collectionItemInfo!!.rowIndex)
    }

    /** LLP 1080.002 D7: `tree --ax` cuts `name`, `value`, and `description` past 200 characters, counts cuts in
     * `truncated.fields`, and sets `nameTruncated: true` only when a name is shortened. */
    @Test fun axReplyCutsElementFieldsAt200CharactersAndMarksNameTruncated() {
        val exact200 = "a".repeat(200)
        val longName = "b".repeat(201)
        val blankName = " ".repeat(201)
        val longValue = "v".repeat(205)
        val longDesc = "d".repeat(210)
        val exactAccess = told(listOf(
            Said(1, 0, Access.BUTTON, exact200, value = exact200, hint = exact200, flags = Access.CLICK),
        ))
        val exactReply = axReply(exactAccess, 500, surface = false)
        assertFalse(exactReply.has("truncated"))
        val exactEl = exactReply.getJSONArray("elements").getJSONObject(0)
        assertEquals(exact200, exactEl.getString("name"))
        assertEquals(exact200, exactEl.getString("value"))
        assertEquals(exact200, exactEl.getString("description"))
        assertFalse(exactEl.has("nameTruncated"))

        val access = told(listOf(
            Said(1, 0, Access.BUTTON, longName, flags = Access.CLICK),
            Said(2, 0, Access.BUTTON, blankName, flags = Access.CLICK),
            Said(3, 0, Access.BUTTON, "Status", value = longValue, hint = longDesc, flags = Access.CLICK),
            Said(4, 0, Access.EDIT, "Secret", value = longValue, flags = Access.CLICK),
        ))
        // Verify hosted password EditText values stay protected and are neither emitted nor counted as truncated.
        val activity = org.robolectric.Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
        val host = Root(activity).also { activity.setContentView(it); it.accessible = true }
        val fields = Fields(activity).also { host.addView(it); host.access.fields = it }
        fields.told(FieldsTest.statement(listOf(
            FieldsTest.Companion.Told(5, 0f, 0f, 200f, 48f, 1, value = longValue),
        )))
        fields.text(5)!!.apply {
            hint = "Password"
            inputType = android.text.InputType.TYPE_CLASS_TEXT or android.text.InputType.TYPE_TEXT_VARIATION_PASSWORD
        }
        val withField = host.access
        withField.told(Access.Told(statement(listOf(
            Said(1, 0, Access.BUTTON, longName, flags = Access.CLICK),
            Said(2, 0, Access.BUTTON, blankName, flags = Access.CLICK),
            Said(3, 0, Access.BUTTON, "Status", value = longValue, hint = longDesc, flags = Access.CLICK),
            Said(5, 0, Access.FIELD, "Password"),
        ))))
        val reply = axReply(
            withField,
            500,
            surface = false,
            hosted = listOf(HostedAx(9, 2, "{}", "m".repeat(210))),
        )
        val elements = reply.getJSONArray("elements")
        assertEquals(4, elements.length())

        val first = elements.getJSONObject(0)
        assertEquals("b".repeat(199) + "\u2026", first.getString("name"))
        assertEquals(200, first.getString("name").length)
        assertTrue(first.getBoolean("nameTruncated"))

        val second = elements.getJSONObject(1)
        assertEquals("", second.getString("name"))
        assertTrue(second.getBoolean("nameTruncated"))

        val third = elements.getJSONObject(2)
        assertEquals("Status", third.getString("name"))
        assertFalse(third.has("nameTruncated"))
        assertEquals("v".repeat(199) + "\u2026", third.getString("value"))
        assertEquals("d".repeat(199) + "\u2026", third.getString("description"))

        val fourth = elements.getJSONObject(3)
        assertEquals("Password", fourth.getString("name"))
        assertFalse(fourth.has("nameTruncated"))
        assertFalse(fourth.has("value"))
        assertTrue(fourth.getJSONObject("states").getBoolean("protected"))

        // 4 element cuts (first name, second blank name, third value, third description) + 1 excluded root cut = 5.
        val truncated = reply.getJSONObject("truncated")
        assertEquals(0, truncated.getInt("elements"))
        assertEquals(5, truncated.getInt("fields"))

        // Non-hosted edit value cut is counted too.
        val editReply = axReply(access, 500, surface = false)
        assertEquals("v".repeat(199) + "\u2026", editReply.getJSONArray("elements").getJSONObject(3).getString("value"))
        assertEquals(5, editReply.getJSONObject("truncated").getInt("fields"))
    }

    @Test @Config(sdk = [34]) @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    fun iframeTestIdReachesHostedWebViewRootOnce() {
        val activity = org.robolectric.Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
        val pkg = activity.packageName
        val manager = activity.getSystemService(android.view.accessibility.AccessibilityManager::class.java)
        val shadow = org.robolectric.Shadows.shadowOf(manager).apply { setEnabled(true) }
        val root = Root(activity).also { activity.setContentView(it); it.accessible = true }
        val natives = Natives(activity, { java.io.File(".") }, emptyMap())
        root.addView(natives, android.widget.FrameLayout.LayoutParams(400, 400))
        root.access.others = { listOfNotNull(natives.takeIf { it.childCount > 0 }) }
        root.access.webView = { natives.webView(it) }
        val decor = activity.window.decorView
        val exact = android.view.View.MeasureSpec.EXACTLY
        decor.measure(android.view.View.MeasureSpec.makeMeasureSpec(400, exact), android.view.View.MeasureSpec.makeMeasureSpec(600, exact))
        decor.layout(0, 0, 400, 600)
        val attach = android.view.View::class.java.getDeclaredField("mAttachInfo").apply { isAccessible = true }.get(root)
        attach.javaClass.getDeclaredField("mWindowVisibility").apply { isAccessible = true }.setInt(attach, android.view.View.VISIBLE)
        attach.javaClass.getDeclaredField("mAccessibilityWindowId").apply { isAccessible = true }.setInt(attach, 7)
        try {
            fun frameProps(src: String, testId: String? = null) = org.json.JSONObject()
                .put("src", src)
                .put("testId", testId ?: org.json.JSONObject.NULL)
                .put("generation", 1).put("slot", 1).put("session", 1)
                .toString()

            // Hosted WebView reports <package>:id/<testId> only under FLAG_REPORT_VIEW_IDS.
            natives.ensure(10, 1, 200, 120, frameProps("https://example.com/a", "deck-frame"), 0)
            natives.unrowed(setOf(10))
            val web = checkNotNull(natives.webView(10))
            assertNull(queryNode(web, Access.HOST, reportIds = false)!!.viewIdResourceName)
            assertEquals("$pkg:id/deck-frame", queryNode(web, Access.HOST, reportIds = true)!!.viewIdResourceName)

            // When a focusable/pressable iframe also has a shared semantic node in Access, that node stays intact
            // while viewIdResourceName is emitted once (on the hosted WebView root, not duplicated on the virtual node).
            root.access.told(Access.Told(statement(listOf(
                Said(10, 0, Access.BUTTON, "Deck", flags = Access.CLICK, testId = "deck-frame"),
            ))))
            val virtualDeck = queryNode(root, 10, reportIds = true)!!
            assertEquals("Deck", virtualDeck.text)
            assertTrue(virtualDeck.isClickable)
            assertNull("virtual node must not duplicate hosted WebView testId", virtualDeck.viewIdResourceName)
            assertEquals("$pkg:id/deck-frame", queryNode(web, Access.HOST, reportIds = true)!!.viewIdResourceName)

            // Updating and clearing testId updates viewIdResourceName and emits a content-changed invalidation.
            val beforeEvents = shadow.sentAccessibilityEvents.size
            natives.ensure(10, 1, 200, 120, frameProps("https://example.com/a", "deck-2"), 0)
            natives.unrowed(setOf(10))
            assertTrue(shadow.sentAccessibilityEvents.drop(beforeEvents).any {
                it.eventType == android.view.accessibility.AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED &&
                    it.contentChangeTypes == android.view.accessibility.AccessibilityEvent.CONTENT_CHANGE_TYPE_UNDEFINED
            })
            assertEquals("$pkg:id/deck-2", queryNode(web, Access.HOST, reportIds = true)!!.viewIdResourceName)

            natives.ensure(10, 1, 200, 120, frameProps("https://example.com/a", null), 0)
            natives.unrowed(setOf(10))
            assertNull(queryNode(web, Access.HOST, reportIds = true)!!.viewIdResourceName)
            assertEquals("", Access.webViewTestId(web))

            // Returning a WebView with a testId to the pool and reusing it for a frame without testId clears the id.
            natives.ensure(10, 1, 200, 120, frameProps("https://example.com/a", "pooled-id"), 0)
            natives.unrowed(setOf(10))
            assertEquals("$pkg:id/pooled-id", queryNode(web, Access.HOST, reportIds = true)!!.viewIdResourceName)
            natives.unrowed(emptySet())
            assertEquals("", Access.webViewTestId(web))
            natives.ensure(11, 1, 200, 120, frameProps("https://example.com/b", null), 0)
            natives.unrowed(setOf(11))
            val reused = checkNotNull(natives.webView(11))
            assertNull(queryNode(reused, Access.HOST, reportIds = true)!!.viewIdResourceName)

            // A WebView with a DOM AccessibilityNodeProvider gets testId on its root only; child nodes and actions stay intact.
            val domQueries = ArrayList<Int>()
            val domActions = ArrayList<Pair<Int, Int>>()
            val providerWeb = object : FrameWebView(activity) {
                private val self get() = this
                private val domProvider = object : android.view.accessibility.AccessibilityNodeProvider() {
                    override fun createAccessibilityNodeInfo(virtualViewId: Int): AccessibilityNodeInfo? {
                        domQueries += virtualViewId
                        return when (virtualViewId) {
                            Access.HOST -> AccessibilityNodeInfo(self).also { info ->
                                onInitializeAccessibilityNodeInfo(info)
                                info.contentDescription = "DOM root"
                            }
                            42 -> AccessibilityNodeInfo(self, 42).also { info ->
                                info.packageName = pkg
                                info.className = "android.widget.TextView"
                                info.text = "Inside frame"
                                info.setParent(self)
                                info.isVisibleToUser = true
                                info.isImportantForAccessibility = true
                            }
                            else -> null
                        }
                    }

                    override fun performAction(virtualViewId: Int, action: Int, arguments: android.os.Bundle?): Boolean {
                        domActions += virtualViewId to action
                        return virtualViewId == 42
                    }
                }
                override fun innerAccessibilityNodeProvider(): android.view.accessibility.AccessibilityNodeProvider = domProvider
            }
            root.addView(providerWeb, android.widget.FrameLayout.LayoutParams(200, 120))
            providerWeb.layout(0, 0, 200, 120)
            Access.setWebViewTestId(providerWeb, "provider-frame")
            assertNull(queryNode(providerWeb, Access.HOST, reportIds = false)!!.viewIdResourceName)
            val providerRoot = queryNode(providerWeb, Access.HOST, reportIds = true)!!
            assertEquals("$pkg:id/provider-frame", providerRoot.viewIdResourceName)
            assertEquals("DOM root", providerRoot.contentDescription)
            val childNode = queryNode(providerWeb, 42, reportIds = true)!!
            assertEquals("Inside frame", childNode.text)
            assertNull("WebView DOM child node must not inherit root testId", childNode.viewIdResourceName)
            assertEquals(listOf(Access.HOST, Access.HOST, 42), domQueries)
            assertTrue(providerWeb.accessibilityNodeProvider!!.performAction(42, AccessibilityNodeInfo.ACTION_CLICK, null))
            assertEquals(listOf(42 to AccessibilityNodeInfo.ACTION_CLICK), domActions)
        } finally {
            natives.destroyAll()
        }
    }

    /** exact2's side of an act: each node and act asked, all taken. */
    @Implements(Native::class, isInAndroidSdk = false)
    class Acts {
        companion object {
            val asked = ArrayList<Pair<Int, Int>>()
            @JvmStatic @Implementation fun __staticInitializer__() {}
            val targets = ArrayList<Pair<Int, Int>>()
            @JvmStatic @Implementation fun accessAct(id: Int, action: Int, value: Float, target: Int): Boolean {
                if (target == 0) asked += id to action else targets += id to target
                return true
            }
            /** The lifts the platform began for a service (LLP 1094.000 D16). */
            val began = ArrayList<Int>()
            @JvmStatic @Implementation fun liftBegan(lift: Int) { began += lift }
        }
    }
}
