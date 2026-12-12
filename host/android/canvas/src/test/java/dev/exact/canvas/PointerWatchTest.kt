package dev.exact.canvas

import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.hardware.input.InputManager
import android.os.Looper
import android.view.InputDevice
import android.view.View
import dev.exact.canvas.HeadlessLaunchTest.Environment
import dev.exact.canvas.HeadlessLaunchTest.Host
import dev.exact.canvas.HeadlessLaunchTest.Reader
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowInputDevice
import org.robolectric.util.ReflectionHelpers
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31], manifest = Config.NONE, shadows = [Host::class, Environment::class, DeviceTest.EnabledInputDevice::class])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class PointerWatchTest {
    private val main = shadowOf(Looper.getMainLooper())
    private val made = ArrayList<org.robolectric.android.controller.ActivityController<Reader>>()
    private var savedTimeZone: java.util.TimeZone? = null

    @Before fun setup() {
        savedTimeZone = java.util.TimeZone.getDefault()
        Host.told.clear(); Host.turns.clear(); Host.windowFolds.clear(); Host.environment.clear(); Environment.values.clear()
        Host.finePointers.clear(); Host.pointerEvents.clear(); Host.mainPointerEvents.clear(); Host.renderOrder.clear()
        Host.onColors = null; Host.onFinePointer = null; Host.backgroundAudioProps = null
        DeviceTest.EnabledInputDevice.disabled.clear()
        Host.asyncStarted = null; Host.configureCommits = true; Host.finePointerCommits = true
        Host.configuredFinePointer = null; Host.startAsyncFinePointer = null
        Host.beforeBackgroundConfigure = null; Host.beforeStartAsync = null; Host.backgroundDue = -1.0
        Host.pageHidden = false; Host.bootResult = true; Host.bootEntered = null; Host.releaseBoot = null
        Host.paint = null; Host.chrome = null
        PointerWatch.resetForTests()
        Exact.owner = null; Exact.reader = null; Exact.live = false; Exact.unshown = false
        ReflectionHelpers.setStaticField(Exact::class.java, "pageHidden", null)
    }

    @After fun finish() {
        made.forEach { it.pause().stop().destroy() }
        Exact.owner?.let { owner ->
            val thread = Owner::class.java.getDeclaredField("thread").apply { isAccessible = true }.get(owner) as LooperThread
            thread.quitSafely(); thread.join(5000)
        }
        PointerWatch.resetForTests()
        Exact.owner = null; Exact.reader = null; Exact.live = false; Exact.unshown = false
        ReflectionHelpers.setStaticField(Exact::class.java, "pageHidden", null)
        savedTimeZone?.let { java.util.TimeZone.setDefault(it) }
    }

    private fun settle() = repeat(3) { main.idle(); Exact.owner?.ask { }; main.idle() }

    private fun headless() {
        var ready: Boolean? = null
        Headless.session(RuntimeEnvironment.getApplication()) { ready = it }
        settle()
        assertEquals(true, ready)
        assertEquals(listOf("start"), Host.told)
        assertNull(Environment.values["EXACT_LAUNCH_URL"])
    }

    private fun start(intent: Intent): org.robolectric.android.controller.ActivityController<Reader> {
        val controller = Robolectric.buildActivity(Reader::class.java, intent.putExtra("splashfade", "1").putExtra("warmlaunch", "0"))
        made += controller
        return controller.create().start().resume()
    }

    @Suppress("DEPRECATION")
    private fun makeMouse(id: Int = 21, external: Boolean = true): InputDevice =
        ShadowInputDevice.makeInputDeviceNamed("USB Mouse").also {
            ReflectionHelpers.setField(it, "mId", id)
            ReflectionHelpers.setField(it, "mSources", InputDevice.SOURCE_MOUSE)
            ReflectionHelpers.setField(it, "mIsExternal", external)
        }

    private fun registeredInputListeners(manager: InputManager): List<InputManager.InputDeviceListener> {
        val delegates = ReflectionHelpers.getField<List<Any>>(manager, "mInputDeviceListeners") ?: return emptyList()
        return delegates.map { ReflectionHelpers.getField<InputManager.InputDeviceListener>(it, "mListener") }
    }

    @Test fun inputDeviceCallbacksSendCurrentReadingAndSkipFramesWithoutCommit() {
        val manager = RuntimeEnvironment.getApplication().getSystemService(Context.INPUT_SERVICE) as InputManager
        val shadow = shadowOf(manager)
        val controller = start(Intent(Intent.ACTION_MAIN))
        settle()
        try {
            assertTrue("PointerWatch is registered on InputManager", PointerWatch in registeredInputListeners(manager))
            val mouse = makeMouse(21)
            shadow.addInputDevice(mouse)
            // While running, a committed pointer report produces a frame and an uncommitted one does not.
            Host.finePointers.clear()
            Host.told.clear()
            Host.finePointerCommits = true
            PointerWatch.onInputDeviceAdded(21)
            settle()
            assertEquals(listOf(6), Host.finePointers.map { it.first })
            assertTrue("a committed report while running produces a frame: ${Host.told}", "frame" in Host.told)

            Host.finePointers.clear()
            Host.told.clear()
            Host.finePointerCommits = false
            PointerWatch.onInputDeviceChanged(21)
            settle()
            assertEquals(listOf(6), Host.finePointers.map { it.first })
            assertFalse("a report no reader took produces no frame while running: ${Host.told}", "frame" in Host.told)
            Host.finePointerCommits = true

            // Disabling the sole fine pointer while still listed notifies false on device change.
            DeviceTest.EnabledInputDevice.disabled.add(21)
            Host.finePointers.clear()
            Host.told.clear()
            PointerWatch.onInputDeviceChanged(21)
            settle()
            assertEquals(listOf(0), Host.finePointers.map { it.first })
            assertTrue("a committed disable while running produces a frame: ${Host.told}", "frame" in Host.told)
            DeviceTest.EnabledInputDevice.disabled.remove(21)

            // Stopping the activity keeps PointerWatch subscribed with the running host so background
            // actions see live unplug events without drawing a frame.
            controller.pause().stop()
            settle()
            assertTrue("PointerWatch stays registered after onStop", PointerWatch in registeredInputListeners(manager))
            shadow.removeInputDevice(21)
            Host.finePointers.clear()
            Host.told.clear()
            Host.turns.clear()
            Host.finePointerCommits = true
            PointerWatch.onInputDeviceRemoved(21)
            settle()
            assertEquals(listOf(0), Host.finePointers.map { it.first })
            assertTrue("a committed report while stopped runs a background turn: ${Host.turns}", "background" in Host.turns)
            assertFalse("a stopped host draws no frame: ${Host.told}", "frame" in Host.told)

            Host.finePointers.clear()
            Host.told.clear()
            Host.turns.clear()
            Host.finePointerCommits = false
            PointerWatch.onInputDeviceRemoved(21)
            settle()
            assertEquals(listOf(0), Host.finePointers.map { it.first })
            assertFalse("an uncommitted report while stopped runs no background turn: ${Host.turns}", "background" in Host.turns)
            assertFalse("an uncommitted report while stopped draws no frame: ${Host.told}", "frame" in Host.told)
            Host.finePointerCommits = true
        } finally {
            shadow.removeInputDevice(21)
        }
    }

    @Test fun finePointerIsToldAtomicallyWithDeviceOnBootAndRestart() {
        val app = RuntimeEnvironment.getApplication()
        val manager = app.getSystemService(Context.INPUT_SERVICE) as InputManager
        val shadow = shadowOf(manager)
        val config = app.resources.configuration
        val previousUiMode = config.uiMode
        val savedScale = android.provider.Settings.Global.getFloat(
            app.contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f
        )
        shadow.addInputDevice(makeMouse(21))
        try {
            val controller = start(Intent(Intent.ACTION_MAIN))
            settle()
            val bootEvents = Host.pointerEvents.toList()
            val bootConfigure = bootEvents.indexOf("configure reduced=false tv=false finePointer=6")
            val bootStart = bootEvents.indexOf("start")
            assertTrue("launch with a mouse tells device+pointer together before boot: $bootEvents",
                bootConfigure in 0 until bootStart && "finePointer 6" !in bootEvents)

            // Stop phone with mouse -> detach mouse + enable Remove Animations -> restart sends both in one configure.
            Host.pointerEvents.clear()
            controller.pause().stop()
            shadow.removeInputDevice(21)
            android.provider.Settings.Global.putFloat(
                app.contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 0f
            )
            controller.restart().resume()
            settle()
            val detachEvents = Host.pointerEvents.toList()
            val configureReduced = detachEvents.indexOf("configure reduced=true tv=false finePointer=0")
            val restartStart = detachEvents.indexOf("start")
            assertTrue("restart sends reduced+pointer together before start: $detachEvents",
                configureReduced in 0 until restartStart && "finePointer 0" !in detachEvents)

            // Stop touch phone with NO mouse -> switch to TV mode + attach mouse -> restart sends one
            // configure with tv=true and finePointer=0, never a separate finePointer(true) on the old phone config.
            Host.pointerEvents.clear()
            controller.pause().stop()
            android.provider.Settings.Global.putFloat(
                app.contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f
            )
            config.uiMode = (previousUiMode and Configuration.UI_MODE_TYPE_MASK.inv()) or Configuration.UI_MODE_TYPE_TELEVISION
            shadow.addInputDevice(makeMouse(21))
            controller.restart().resume()
            settle()
            val tvEvents = Host.pointerEvents.toList()
            val tvConfigure = tvEvents.indexOf("configure reduced=false tv=true finePointer=0")
            val tvStart = tvEvents.indexOf("start")
            assertTrue("phone->TV+mouse restart never commits finePointer 6: $tvEvents",
                tvConfigure in 0 until tvStart && "finePointer 6" !in tvEvents)

            // Stop TV with mouse -> switch back to phone with mouse -> restart restores phone + mouse in one configure.
            Host.pointerEvents.clear()
            controller.pause().stop()
            config.uiMode = previousUiMode
            controller.restart().resume()
            settle()
            val phoneEvents = Host.pointerEvents.toList()
            val phoneConfigure = phoneEvents.indexOf("configure reduced=false tv=false finePointer=6")
            val phoneStart = phoneEvents.indexOf("start")
            assertTrue("TV->phone+mouse restart restores both in one configure: $phoneEvents",
                phoneConfigure in 0 until phoneStart && "finePointer 6" !in phoneEvents)
        } finally {
            config.uiMode = previousUiMode
            android.provider.Settings.Global.putFloat(
                app.contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, savedScale
            )
            shadow.removeInputDevice(21)
        }
    }

    @Test fun headlessSessionTellsPointerWithDeviceAndKeepsSubscriptionAcrossWakes() {
        val app = RuntimeEnvironment.getApplication()
        val manager = app.getSystemService(Context.INPUT_SERVICE) as InputManager
        val shadow = shadowOf(manager)
        shadow.addInputDevice(makeMouse(21))
        try {
            headless()
            val events = Host.pointerEvents.toList()
            val configureAt = events.indexOf("configure reduced=false tv=false finePointer=6")
            val startAt = events.indexOf("start")
            assertTrue("headless boot with mouse tells device+pointer together before start: $events",
                configureAt in 0 until startAt && "finePointer 6" !in events)
            assertTrue("headless boot registers PointerWatch on InputManager",
                PointerWatch in registeredInputListeners(manager))

            // Unplugging the mouse while headless notifies the running host through PointerWatch.
            shadow.removeInputDevice(21)
            Host.finePointers.clear()
            PointerWatch.onInputDeviceRemoved(21)
            settle()
            assertEquals(listOf(0), Host.finePointers.map { it.first })

            // Re-attach, then unplug without delivering an InputDeviceListener callback: a subsequent
            // headless wake with an unchanged device uses the commit-checked finePointer path before activating.
            shadow.addInputDevice(makeMouse(21))
            PointerWatch.onInputDeviceAdded(21)
            settle()
            shadow.removeInputDevice(21)
            Host.pointerEvents.clear()
            var secondReady: Boolean? = null
            Headless.session(app) { secondReady = it }
            settle()
            assertEquals(true, secondReady)
            val unplugEvents = Host.pointerEvents.toList()
            val unplugPointer = unplugEvents.indexOf("finePointer 0")
            val unplugActive = unplugEvents.indexOf("dataActive true")
            assertTrue("headless wake refreshes unplugged pointer via finePointer before owner.active: $unplugEvents",
                unplugPointer in 0 until unplugActive && unplugEvents.none { it.startsWith("configure ") })
        } finally {
            shadow.removeInputDevice(21)
        }
        // Television headless cold-start tells tv=true and finePointer=0 in one configure call before start,
        // and a subsequent wake after switching to touch-phone mode refreshes device and pointer together before owner.active.
        Exact.owner?.let { owner ->
            val thread = Owner::class.java.getDeclaredField("thread").apply { isAccessible = true }.get(owner) as LooperThread
            thread.quitSafely(); thread.join(5000)
        }
        PointerWatch.resetForTests()
        Exact.owner = null; Exact.live = false; Exact.unshown = false
        Host.told.clear(); Host.turns.clear(); Host.finePointers.clear(); Host.pointerEvents.clear()
        val config = app.resources.configuration
        val previousUiMode = config.uiMode
        shadow.addInputDevice(makeMouse(21))
        try {
            config.uiMode = (previousUiMode and Configuration.UI_MODE_TYPE_MASK.inv()) or Configuration.UI_MODE_TYPE_TELEVISION
            headless()
            val events = Host.pointerEvents.toList()
            val configureAt = events.indexOf("configure reduced=false tv=true finePointer=0")
            val startAt = events.indexOf("start")
            assertTrue("headless TV boot tells tv=true and finePointer=0 before start: $events",
                configureAt in 0 until startAt && "finePointer 6" !in events)

            config.uiMode = (previousUiMode and Configuration.UI_MODE_TYPE_MASK.inv()) or Configuration.UI_MODE_TYPE_NORMAL
            Host.pointerEvents.clear()
            var phoneWakeReady: Boolean? = null
            Headless.session(app) { phoneWakeReady = it }
            settle()
            assertEquals(true, phoneWakeReady)
            val wakeEvents = Host.pointerEvents.toList()
            val wakeConfigure = wakeEvents.indexOf("configure reduced=false tv=false finePointer=6")
            val wakeActive = wakeEvents.indexOf("dataActive true")
            assertTrue("headless TV->phone wake with mouse refreshes device+pointer together before owner.active: $wakeEvents",
                wakeConfigure in 0 until wakeActive && "finePointer 6" !in wakeEvents)
        } finally {
            config.uiMode = previousUiMode
            shadow.removeInputDevice(21)
        }
    }

    @Test fun ownerlessColdLaunchPublishesInitialSnapshotBeforeLoaderAndPumpsStoppedCommits() {
        val app = RuntimeEnvironment.getApplication()
        val manager = app.getSystemService(Context.INPUT_SERVICE) as InputManager
        val shadow = shadowOf(manager)
        val loaderEnteredConfigure = CountDownLatch(1)
        val releaseConfigure = CountDownLatch(1)
        val startAsyncEntered = CountDownLatch(1)
        val releaseStartAsync = CountDownLatch(1)
        val started = CountDownLatch(1)
        Host.beforeBackgroundConfigure = {
            loaderEnteredConfigure.countDown()
            check(releaseConfigure.await(5, TimeUnit.SECONDS)) { "configure release timed out" }
        }
        Host.beforeStartAsync = {
            startAsyncEntered.countDown()
            check(releaseStartAsync.await(5, TimeUnit.SECONDS)) { "startAsync release timed out" }
        }
        Host.asyncStarted = started
        val controller = Robolectric.buildActivity(
            Reader::class.java,
            Intent(Intent.ACTION_MAIN).putExtra("owner", "0").putExtra("splashfade", "1").putExtra("warmlaunch", "0"),
        )
        made += controller
        try {
            controller.create()
            // Initial snapshot must already be published on the main thread before create() returns
            // so a mouse attachment callback before startAsync is never overwritten by a stale configure(false).
            val publishedBeforeReturn = "configure reduced=false tv=false finePointer=0" in Host.mainPointerEvents
            // Attach a mouse while the loader is paused before startAsync.
            if (!publishedBeforeReturn) {
                assertTrue("background loader reached configure", loaderEnteredConfigure.await(5, TimeUnit.SECONDS))
            } else {
                assertTrue("loader reached startAsync", startAsyncEntered.await(5, TimeUnit.SECONDS))
            }
            shadow.addInputDevice(makeMouse(21))
            PointerWatch.onInputDeviceAdded(21)
            releaseConfigure.countDown()
            releaseStartAsync.countDown()
            assertTrue("exact-load reached startAsync", started.await(5, TimeUnit.SECONDS))
            assertTrue("initial owner=0 snapshot published on main thread before loader runs: ${Host.mainPointerEvents}",
                publishedBeforeReturn)
            assertEquals("boot sees mouse attached before startAsync: ${Host.pointerEvents}", 6, Host.startAsyncFinePointer)
            assertEquals("configured state stays true after loader runs: ${Host.pointerEvents}", 6, Host.configuredFinePointer)
            val events = Host.pointerEvents.toList()
            val initialConfigure = events.indexOf("configure reduced=false tv=false finePointer=0")
            val attachCallback = events.indexOf("finePointer 6")
            assertTrue("initial configure precedes attach callback: $events",
                initialConfigure in 0 until attachCallback)
            assertFalse("attach before adoption produces no premature frame: ${Host.told}", "frame" in Host.told)

            // Start, resume, attach and lay out the owner=0 reader so it adopts the host and installs wakes.
            controller.start().resume().visible()
            val reader = controller.get()
            assertTrue("owner=0 view is attached to window", reader.view.isAttachedToWindow)
            reader.view.layout(0, 0, 64, 64)

            // Running owner=0 reader pumps a frame on a committed pointer report and skips frames without a commit.
            Host.told.clear()
            Host.turns.clear()
            Host.finePointers.clear()
            Host.finePointerCommits = true
            PointerWatch.onInputDeviceChanged(21)
            assertEquals(listOf(6), Host.finePointers.map { it.first })
            assertTrue("running owner=0 reader pumps a frame on commit: ${Host.told}", "frame" in Host.told)

            Host.told.clear()
            Host.finePointers.clear()
            Host.finePointerCommits = false
            PointerWatch.onInputDeviceChanged(21)
            assertEquals(listOf(6), Host.finePointers.map { it.first })
            assertFalse("running owner=0 reader skips frame without commit: ${Host.told}", "frame" in Host.told)
            Host.finePointerCommits = true

            // Stopping the owner=0 activity routes a committed pointer change through ExactView.pump(),
            // running a background turn and scheduling any armed after(...) timer without drawing a frame.
            shadow.removeInputDevice(21)
            controller.pause().stop()
            Host.told.clear()
            Host.turns.clear()
            Host.finePointers.clear()
            Host.backgroundDue = 50.0
            shadow.addInputDevice(makeMouse(21))
            PointerWatch.onInputDeviceAdded(21)
            assertEquals(listOf(6), Host.finePointers.map { it.first })
            assertEquals("stopped owner=0 commit runs one background turn immediately: ${Host.turns}",
                listOf("background"), Host.turns.toList())
            assertFalse("stopped owner=0 commit draws no frame: ${Host.told}", "frame" in Host.told)
            // The armed 50 ms background timer fires on the main looper without any resume or unrelated wake.
            Host.backgroundDue = -1.0
            main.idleFor(50, TimeUnit.MILLISECONDS)
            assertEquals("armed background timer fires after 50 ms while stopped: ${Host.turns}",
                listOf("background", "background"), Host.turns.toList())
            assertFalse("stopped background timer draws no frame: ${Host.told}", "frame" in Host.told)

            // Uncommitted pointer callback while stopped runs neither a background turn nor a frame.
            Host.told.clear()
            Host.turns.clear()
            Host.finePointers.clear()
            Host.finePointerCommits = false
            PointerWatch.onInputDeviceChanged(21)
            assertEquals(listOf(6), Host.finePointers.map { it.first })
            assertFalse("uncommitted stopped owner=0 callback runs no background turn: ${Host.turns}", "background" in Host.turns)
            assertFalse("uncommitted stopped owner=0 callback draws no frame: ${Host.told}", "frame" in Host.told)
            Host.finePointerCommits = true
        } finally {
            releaseConfigure.countDown()
            releaseStartAsync.countDown()
            shadow.removeInputDevice(21)
        }
    }

    @Test fun ownerlessAsyncAdoptionAppliesCurrentPointerAndDeviceInOneUpdateBeforeFirstDraw() {
        val app = RuntimeEnvironment.getApplication()
        val manager = app.getSystemService(Context.INPUT_SERVICE) as InputManager
        val shadow = shadowOf(manager)
        val config = app.resources.configuration
        val previousUiMode = config.uiMode
        val started = CountDownLatch(1)
        Host.asyncStarted = started
        val controller = start(Intent(Intent.ACTION_MAIN).putExtra("owner", "0"))
        val bitmap = Bitmap.createBitmap(64, 64, Bitmap.Config.ARGB_8888)
        try {
            assertTrue("exact-load reached startAsync", started.await(5, TimeUnit.SECONDS))
            val reader = controller.get()
            assertNull(reader.view.owner)
            assertTrue(reader.view.booting)
            // Attaching a mouse after boot started reaches the adopting main thread in one configure call before frame.
            Host.paint = Host.rectangle(Color.BLUE)
            shadow.addInputDevice(makeMouse(21))
            Host.mainPointerEvents.clear()
            reader.view.layout(0, 0, 64, 64)
            reader.view.draw(Canvas(bitmap))
            val events = Host.mainPointerEvents.toList()
            val adoptAt = events.indexOf("adopt")
            val configureAt = events.indexOf("configure reduced=false tv=false finePointer=6")
            val frameAt = events.indexOf("frame")
            assertTrue("adoption applies device+pointer in one update on main thread before frame: $events",
                adoptAt >= 0 && configureAt > adoptAt && frameAt > configureAt && "finePointer 6" !in events)
            assertEquals(Color.BLUE, bitmap.getPixel(12, 12))

            // Recreating an owner=0 activity from touch phone (no mouse) into TV mode with a mouse attached
            // applies tv=true and finePointer=0 in one configure call on the adopting main thread,
            // never committing finePointer(true) against the retained phone configuration.
            shadow.removeInputDevice(21)
            val recreated = CountDownLatch(1)
            Host.asyncStarted = recreated
            Host.pointerEvents.clear()
            config.uiMode = (previousUiMode and Configuration.UI_MODE_TYPE_MASK.inv()) or Configuration.UI_MODE_TYPE_TELEVISION
            shadow.addInputDevice(makeMouse(21))
            val tvController = start(Intent(Intent.ACTION_MAIN).putExtra("owner", "0"))
            assertTrue("recreated exact-load reached startAsync", recreated.await(5, TimeUnit.SECONDS))
            val tvReader = tvController.get()
            assertNull(tvReader.view.owner)
            assertTrue(tvReader.view.booting)
            Host.paint = Host.rectangle(Color.GREEN)
            Host.mainPointerEvents.clear()
            tvReader.view.layout(0, 0, 64, 64)
            tvReader.view.draw(Canvas(bitmap))
            val tvEvents = Host.mainPointerEvents.toList()
            val tvAdopt = tvEvents.indexOf("adopt")
            val tvConfigure = tvEvents.indexOf("configure reduced=false tv=true finePointer=0")
            val tvFrame = tvEvents.indexOf("frame")
            assertTrue("recreated owner=0 TV applies device+pointer atomically before frame: $tvEvents",
                tvAdopt >= 0 && tvConfigure > tvAdopt && tvFrame > tvConfigure &&
                "finePointer 6" !in Host.pointerEvents)
            assertEquals(Color.GREEN, bitmap.getPixel(12, 12))
        } finally {
            config.uiMode = previousUiMode
            bitmap.recycle()
            shadow.removeInputDevice(21)
        }
    }

    @Test fun aDriveReadsNoInputDevice() {
        val app = RuntimeEnvironment.getApplication()
        val shadow = shadowOf(app.getSystemService(Context.INPUT_SERVICE) as InputManager)
        val unread = object : android.content.ContextWrapper(app) {
            override fun getApplicationContext(): Context = this
            override fun getSystemService(name: String): Any? {
                check(name != Context.INPUT_SERVICE) { "a drive read the input devices" }
                return super.getSystemService(name)
            }
        }
        shadow.addInputDevice(makeMouse(21))
        try {
            assertEquals(6, Device.reportsFinePointer(app))
            for (mode in listOf("1", "live")) {
                Environment.values["EXACT_AGENT"] = mode
                assertEquals(mode, 0, Device.reportsFinePointer(unread))
                PointerWatch.start(unread)
            }
            start(Intent(Intent.ACTION_MAIN))
            settle()
            assertTrue("drive boot sends finePointer=0: ${Host.pointerEvents}",
                Host.pointerEvents.any { it.endsWith("finePointer=0") } &&
                Host.pointerEvents.none { it.contains("finePointer=6") || it == "finePointer 6" })
        } finally {
            shadow.removeInputDevice(21)
        }
    }

    @Test fun configurationChangeToAndFromTelevisionTellsModeInOneConfigureCall() {
        val manager = RuntimeEnvironment.getApplication().getSystemService(Context.INPUT_SERVICE) as InputManager
        val shadow = shadowOf(manager)
        shadow.addInputDevice(makeMouse(21))
        val controller = start(Intent(Intent.ACTION_MAIN))
        settle()
        val reader = controller.get()
        val config = reader.resources.configuration
        val previousUiMode = config.uiMode
        try {
            Host.pointerEvents.clear()
            config.uiMode = (previousUiMode and Configuration.UI_MODE_TYPE_MASK.inv()) or Configuration.UI_MODE_TYPE_TELEVISION
            reader.onConfigurationChanged(Configuration(config))
            settle()
            assertEquals(listOf("configure reduced=false tv=true finePointer=0"),
                Host.pointerEvents.filter { !it.startsWith("frame") })

            Host.pointerEvents.clear()
            config.uiMode = (previousUiMode and Configuration.UI_MODE_TYPE_MASK.inv()) or Configuration.UI_MODE_TYPE_NORMAL
            reader.onConfigurationChanged(Configuration(config))
            settle()
            assertEquals(listOf("configure reduced=false tv=false finePointer=6"),
                Host.pointerEvents.filter { !it.startsWith("frame") })
        } finally {
            config.uiMode = previousUiMode
            shadow.removeInputDevice(21)
        }
    }

    @Test fun headlessInputCallbackDeliversDeviceAndPointerTogetherWhenDeviceClassChanges() {
        val app = RuntimeEnvironment.getApplication()
        val manager = app.getSystemService(Context.INPUT_SERVICE) as InputManager
        val shadow = shadowOf(manager)
        val config = app.resources.configuration
        val previousUiMode = config.uiMode
        val previousTouchscreen = config.touchscreen
        try {
            // Boot headless in TV mode with no mouse attached.
            config.uiMode = (previousUiMode and Configuration.UI_MODE_TYPE_MASK.inv()) or Configuration.UI_MODE_TYPE_TELEVISION
            config.touchscreen = Configuration.TOUCHSCREEN_NOTOUCH
            headless()
            val bootEvents = Host.pointerEvents.toList()
            val bootConfigure = bootEvents.indexOf("configure reduced=false tv=true finePointer=0")
            val bootStart = bootEvents.indexOf("start")
            assertTrue("headless TV boot tells tv=true and finePointer=0 before start: $bootEvents",
                bootConfigure in 0 until bootStart && "finePointer 6" !in bootEvents)

            // Switch to touch-phone mode and attach a mouse without any second Headless.session wake.
            config.uiMode = (previousUiMode and Configuration.UI_MODE_TYPE_MASK.inv()) or Configuration.UI_MODE_TYPE_NORMAL
            config.touchscreen = Configuration.TOUCHSCREEN_FINGER
            Host.pointerEvents.clear()
            Host.turns.clear()
            shadow.addInputDevice(makeMouse(21))
            PointerWatch.onInputDeviceAdded(21)
            settle()
            val phoneEvents = Host.pointerEvents.toList()
            assertEquals("TV->phone input callback sends device and pointer together: $phoneEvents",
                listOf("configure reduced=false tv=false finePointer=6"), phoneEvents)
            assertTrue("headless TV->phone callback schedules background turn: ${Host.turns}", "background" in Host.turns)

            // Detaching the mouse in the same device class uses the pointer-only fast path.
            Host.pointerEvents.clear()
            shadow.removeInputDevice(21)
            PointerWatch.onInputDeviceRemoved(21)
            settle()
            assertEquals(listOf("finePointer 0"), Host.pointerEvents.toList())

            // Switching back to TV mode and attaching a mouse without a second wake suppresses secondary input atomically.
            config.uiMode = (previousUiMode and Configuration.UI_MODE_TYPE_MASK.inv()) or Configuration.UI_MODE_TYPE_TELEVISION
            config.touchscreen = Configuration.TOUCHSCREEN_NOTOUCH
            Host.pointerEvents.clear()
            shadow.addInputDevice(makeMouse(21))
            PointerWatch.onInputDeviceAdded(21)
            settle()
            assertEquals(listOf("configure reduced=false tv=true finePointer=0"), Host.pointerEvents.toList())
        } finally {
            config.uiMode = previousUiMode
            config.touchscreen = previousTouchscreen
            shadow.removeInputDevice(21)
        }
    }

    @Test @Config(sdk = [34]) fun ownerlessRunningConfigurationChangeCoalescesDevicePaletteAndWindowBeforeDraw() {
        val app = RuntimeEnvironment.getApplication()
        val uiModeManager = app.getSystemService(android.app.UiModeManager::class.java)
        val controller = start(Intent(Intent.ACTION_MAIN).putExtra("owner", "0").putExtra("asyncboot", "0"))
        controller.visible()
        val reader = controller.get()
        val config = reader.resources.configuration
        val previousUiMode = config.uiMode
        val bitmap = Bitmap.createBitmap(64, 64, Bitmap.Config.ARGB_8888)
        try {
            Host.paint = Host.rectangle(Color.BLUE)
            reader.view.layout(0, 0, 64, 64)
            reader.view.draw(Canvas(bitmap))
            main.idle()
            assertEquals(Color.BLUE, bitmap.getPixel(12, 12))

            // Running owner=0 onConfigurationChanged changing Device (highContrast + tv), Palette (contrast)
            // and window() (TV scale) must defer take() until onDraw() so one frame sees all three updates.
            shadowOf(reader.view).clearWasInvalidated()
            Host.renderOrder.clear()
            Host.turns.clear()
            Host.paint = Host.rectangle(Color.RED)
            Host.onColors = { Host.paint = Host.rectangle(Color.GREEN) }
            shadowOf(uiModeManager).setContrast(1.0f)
            config.uiMode = (previousUiMode and Configuration.UI_MODE_TYPE_MASK.inv()) or Configuration.UI_MODE_TYPE_TELEVISION
            reader.onConfigurationChanged(Configuration(config))
            assertEquals("running onConfigurationChanged coalesces without a premature frame: ${Host.renderOrder}",
                listOf("configure", "colors", "window"), Host.renderOrder.toList())
            assertTrue("view was invalidated for onDraw()", shadowOf(reader.view).wasInvalidated())

            reader.view.draw(Canvas(bitmap))
            assertEquals("onDraw takes one frame after configure, colors and window: ${Host.renderOrder}",
                listOf("configure", "colors", "window", "frame"), Host.renderOrder.toList())
            assertEquals("onDraw paints the post-palette stream, not a stale pre-colors pump",
                Color.GREEN, bitmap.getPixel(12, 12))

            // While stopped, onConfigurationChanged still pumps background work and arms timers without drawing.
            controller.pause().stop()
            main.idle()
            Host.renderOrder.clear()
            Host.turns.clear()
            Host.backgroundDue = 50.0
            config.uiMode = previousUiMode
            reader.onConfigurationChanged(Configuration(config))
            assertFalse("stopped onConfigurationChanged draws no frame: ${Host.renderOrder}", "frame" in Host.renderOrder)
            assertEquals("stopped onConfigurationChanged runs a background turn: ${Host.turns}",
                listOf("background"), Host.turns.toList())
            Host.backgroundDue = -1.0
            main.idleFor(50, TimeUnit.MILLISECONDS)
            assertEquals("stopped onConfigurationChanged arms its background timer: ${Host.turns}",
                listOf("background", "background"), Host.turns.toList())
        } finally {
            shadowOf(uiModeManager).setContrast(0.0f)
            config.uiMode = previousUiMode
            bitmap.recycle()
        }
    }

    @Test fun ownerlessPointerCommitReconcilesDetachedAudioAfterReaderRelease() {
        val app = RuntimeEnvironment.getApplication()
        val manager = app.getSystemService(Context.INPUT_SERVICE) as InputManager
        val shadow = shadowOf(manager)
        val controller = Robolectric.buildActivity(
            Reader::class.java,
            Intent(Intent.ACTION_MAIN).putExtra("owner", "0").putExtra("asyncboot", "0")
                .putExtra("splashfade", "1").putExtra("warmlaunch", "0"),
        ).create().start().resume().visible()
        val reader = controller.get()
        reader.view.layout(0, 0, 64, 64)
        var released = false
        var playingInBackground = true
        val player = object : VideoPlayer {
            override val view = View(app)
            override val lendable = false
            override val engaged = true
            override val backgroundPlayback: Boolean get() = playingInBackground
            override val controller: View? = null
            override fun bind(sink: MediaSink) {}
            override fun update(props: JSONObject, width: Int, height: Int, from: MediaRecord.Resume?) {
                if (props.optBoolean("paused")) playingInBackground = false
            }
            override fun shown(inView: Boolean) {}
            override fun snapshot(): MediaRecord.Resume? = null
            override fun stop() {}
            override fun release() { released = true }
        }
        val audio = JSONObject().put("slot", 0).put("generation", 1).put("session", 1L)
            .put("src", "https://example.com/a.mp3").put("audio", true).put("paused", false)
        val allocation = MediaAllocation(1, audio)
        val loan = AudioLoan(MediaRecords.of(allocation), player)
        var destroyed = false
        try {
            Host.backgroundAudioProps = audio.toString()
            BackgroundAudio.detach(loan, app)
            main.idle()
            assertFalse("detached audio stays active before reader release", released)

            controller.pause().stop().destroy()
            destroyed = true
            main.idle()
            assertNull("activity release cleared Exact.reader", Exact.reader)
            assertTrue("host remains live after reader release", Exact.live)
            assertFalse("detached audio survives reader release", released)

            // Uncommitted pointer callback does not run a spurious turn or stop playback.
            Host.turns.clear()
            Host.finePointerCommits = false
            shadow.addInputDevice(makeMouse(21))
            PointerWatch.onInputDeviceAdded(21)
            main.idle()
            assertFalse("uncommitted callback leaves detached audio running", released)
            assertFalse("uncommitted callback runs no background turn: ${Host.turns}", "background" in Host.turns)

            // Committed pointer callback pauses detached audio via Exact.mainThreadTurned() even with no reader.
            Host.turns.clear()
            Host.finePointerCommits = true
            Host.onFinePointer = { bits ->
                if (bits != 0) Host.backgroundAudioProps = JSONObject(audio.toString()).put("paused", true).toString()
            }
            PointerWatch.onInputDeviceChanged(21)
            main.idle()
            assertTrue("committed pointer change reaches detached audio without a reader", released)
        } finally {
            BackgroundAudio.take(allocation)?.player?.release()
            MediaRecords.forget(loan.record)
            shadow.removeInputDevice(21)
            if (!destroyed) controller.pause().stop().destroy()
        }
    }

    @Test fun stoppedActivityReceivesReturnToPhoneAfterInputListenerReportedTelevision() {
        val app = RuntimeEnvironment.getApplication()
        val shadow = shadowOf(app.getSystemService(Context.INPUT_SERVICE) as InputManager)
        shadow.addInputDevice(makeMouse(21))
        val controller = start(Intent(Intent.ACTION_MAIN))
        settle()
        val reader = controller.get()
        val appConfig = app.resources.configuration
        val activityConfig = reader.resources.configuration
        val previousAppUi = appConfig.uiMode
        val previousActivityUi = activityConfig.uiMode
        try {
            controller.pause().stop()
            settle()
            // While stopped, switch to TV mode and let PointerWatch report TV to the host.
            Host.pointerEvents.clear()
            appConfig.uiMode = (previousAppUi and Configuration.UI_MODE_TYPE_MASK.inv()) or Configuration.UI_MODE_TYPE_TELEVISION
            PointerWatch.onInputDeviceChanged(21)
            settle()
            assertEquals(listOf("configure reduced=false tv=true finePointer=0"),
                Host.pointerEvents.filter { !it.startsWith("frame") })

            // Switch back to phone mode and deliver a configuration change to the stopped activity:
            // shared last-submitted device state must not skip the return to phone + mouse.
            Host.pointerEvents.clear()
            appConfig.uiMode = previousAppUi
            activityConfig.uiMode = previousActivityUi
            reader.onConfigurationChanged(Configuration(activityConfig))
            settle()
            assertEquals("return to phone must not be skipped by stale activity cache: ${Host.pointerEvents}",
                listOf("configure reduced=false tv=false finePointer=6"),
                Host.pointerEvents.filter { !it.startsWith("frame") })
        } finally {
            appConfig.uiMode = previousAppUi
            activityConfig.uiMode = previousActivityUi
            shadow.removeInputDevice(21)
        }
    }

    @Test fun headlessApplicationConfigurationChangeUpdatesDeviceAndPointerTogether() {
        val app = RuntimeEnvironment.getApplication()
        val shadow = shadowOf(app.getSystemService(Context.INPUT_SERVICE) as InputManager)
        val config = app.resources.configuration
        val previousUi = config.uiMode
        shadow.addInputDevice(makeMouse(21))
        try {
            headless()
            assertTrue("headless phone boot with mouse reports finePointer=6: ${Host.pointerEvents}",
                "configure reduced=false tv=false finePointer=6" in Host.pointerEvents)

            // Switch to TV mode without moving/reconnecting the mouse: Application.onConfigurationChanged updates both.
            Host.pointerEvents.clear()
            Host.turns.clear()
            config.uiMode = (previousUi and Configuration.UI_MODE_TYPE_MASK.inv()) or Configuration.UI_MODE_TYPE_TELEVISION
            app.onConfigurationChanged(Configuration(config))
            settle()
            assertEquals("headless phone->TV config change submits tv=true and finePointer=0 together",
                listOf("configure reduced=false tv=true finePointer=0"), Host.pointerEvents.toList())
            assertTrue("headless config change schedules background turn: ${Host.turns}", "background" in Host.turns)

            // Switch back to phone mode without moving/reconnecting the mouse: restores phone + mouse together.
            Host.pointerEvents.clear()
            config.uiMode = previousUi
            app.onConfigurationChanged(Configuration(config))
            settle()
            assertEquals("headless TV->phone config change restores tv=false and finePointer=6 together",
                listOf("configure reduced=false tv=false finePointer=6"), Host.pointerEvents.toList())

            // Once a foreground activity runs, Application.onConfigurationChanged defers to the activity.
            start(Intent(Intent.ACTION_MAIN))
            settle()
            Host.pointerEvents.clear()
            config.uiMode = (previousUi and Configuration.UI_MODE_TYPE_MASK.inv()) or Configuration.UI_MODE_TYPE_TELEVISION
            app.onConfigurationChanged(Configuration(config))
            settle()
            assertTrue("running activity skips duplicate application config delivery: ${Host.pointerEvents}",
                Host.pointerEvents.none { it.startsWith("configure ") })
        } finally {
            config.uiMode = previousUi
            shadow.removeInputDevice(21)
        }
    }

    @Test @Config(sdk = [34]) fun ownerlessDeviceClassCallbackAndTakenFrameRefreshForConfigurationChange() {
        val app = RuntimeEnvironment.getApplication()
        val shadow = shadowOf(app.getSystemService(Context.INPUT_SERVICE) as InputManager)
        val uiModeManager = app.getSystemService(android.app.UiModeManager::class.java)
        val controller = start(Intent(Intent.ACTION_MAIN).putExtra("owner", "0").putExtra("asyncboot", "0"))
        controller.visible()
        val reader = controller.get()
        val config = reader.resources.configuration
        val previousUi = config.uiMode
        val bitmap = Bitmap.createBitmap(64, 64, Bitmap.Config.ARGB_8888)
        try {
            Host.paint = Host.rectangle(Color.BLUE)
            reader.view.layout(0, 0, 64, 64)
            reader.view.draw(Canvas(bitmap))
            main.idle()
            assertEquals(Color.BLUE, bitmap.getPixel(12, 12))

            // Device-class callback arriving before onConfigurationChanged in a running owner=0 activity
            // defers the foreground draw so configure, colors, and window coalesce into one onDraw() frame.
            Host.renderOrder.clear()
            Host.paint = Host.rectangle(Color.RED)
            Host.onColors = { Host.paint = Host.rectangle(Color.GREEN) }
            shadowOf(uiModeManager).setContrast(1.0f)
            config.uiMode = (previousUi and Configuration.UI_MODE_TYPE_MASK.inv()) or Configuration.UI_MODE_TYPE_TELEVISION
            shadow.addInputDevice(makeMouse(21))
            PointerWatch.onInputDeviceAdded(21)
            assertFalse("foreground device-class callback must not pump a frame before onConfigurationChanged: ${Host.renderOrder}",
                "frame" in Host.renderOrder)
            reader.onConfigurationChanged(Configuration(config))
            assertEquals("callback + onConfigurationChanged coalesce configure, colors, and window before draw",
                listOf("configure", "colors", "window"), Host.renderOrder.toList())
            reader.view.draw(Canvas(bitmap))
            assertEquals("onDraw takes one frame with the updated palette and window",
                listOf("configure", "colors", "window", "frame"), Host.renderOrder.toList())
            assertEquals(Color.GREEN, bitmap.getPixel(12, 12))

            // A foreground device-class callback with no subsequent onConfigurationChanged still draws on onDraw().
            Host.onColors = null
            Host.renderOrder.clear()
            Host.paint = Host.rectangle(Color.CYAN)
            config.uiMode = previousUi
            PointerWatch.onInputDeviceChanged(21)
            assertEquals(listOf("configure"), Host.renderOrder.toList())
            reader.view.draw(Canvas(bitmap))
            assertEquals(listOf("configure", "frame"), Host.renderOrder.toList())
            assertEquals(Color.CYAN, bitmap.getPixel(12, 12))

            // Even when an earlier same-class pump marked taken=true, a later configuration update before onDraw()
            // clears taken so onDraw() takes a fresh frame with the new palette instead of replaying the old one.
            shadowOf(uiModeManager).setContrast(0.0f)
            Host.paint = Host.rectangle(Color.BLUE)
            reader.onConfigurationChanged(Configuration(config))
            reader.view.draw(Canvas(bitmap))
            assertEquals(Color.BLUE, bitmap.getPixel(12, 12))

            Host.renderOrder.clear()
            Host.paint = Host.rectangle(Color.RED)
            PointerWatch.onInputDeviceChanged(21) // pumps frame -> sets taken=true
            assertTrue("same-class commit pumped frame: ${Host.renderOrder}", "frame" in Host.renderOrder)
            Host.renderOrder.clear()
            Host.onColors = { Host.paint = Host.rectangle(Color.MAGENTA) }
            shadowOf(uiModeManager).setContrast(1.0f)
            reader.onConfigurationChanged(Configuration(config))
            reader.view.draw(Canvas(bitmap))
            assertEquals("onDraw takes a fresh frame after configuration updates invalidated taken",
                listOf("configure", "colors", "frame"), Host.renderOrder.toList())
            assertEquals(Color.MAGENTA, bitmap.getPixel(12, 12))
        } finally {
            Host.onColors = null
            shadowOf(uiModeManager).setContrast(0.0f)
            config.uiMode = previousUi
            shadow.removeInputDevice(21)
            bitmap.recycle()
        }
    }

    @Test fun headlessWakeOnRunningForegroundAppSkipsConfigureAndFrameWhenUnchanged() {
        val app = RuntimeEnvironment.getApplication()
        val manager = app.getSystemService(Context.INPUT_SERVICE) as InputManager
        val shadow = shadowOf(manager)
        val controller = start(Intent(Intent.ACTION_MAIN))
        settle()
        val reader = controller.get()
        val config = reader.resources.configuration
        val previousUi = config.uiMode
        try {
            // Unchanged device and pointer on an idle foreground app: no configure, no frame.
            Host.told.clear()
            Host.pointerEvents.clear()
            Host.finePointers.clear()
            Host.renderOrder.clear()
            Host.finePointerCommits = false
            var ready: Boolean? = null
            Headless.session(app) { ready = it }
            settle()
            assertEquals(true, ready)
            assertFalse("unchanged headless wake must not call configure: ${Host.pointerEvents}",
                Host.pointerEvents.any { it.startsWith("configure ") })
            assertFalse("unchanged headless wake must not call Native.frame: ${Host.told}",
                "frame" in Host.told)
            val fpAt = Host.pointerEvents.indexOf("finePointer 0")
            val activeAt = Host.pointerEvents.indexOf("dataActive false")
            assertTrue("unchanged wake uses commit-checked finePointer before active: ${Host.pointerEvents}",
                fpAt in 0 until activeAt)

            // Mouse attached without an InputDeviceListener callback, device unchanged: finePointer commits a frame without configure.
            shadow.addInputDevice(makeMouse(21))
            Host.told.clear()
            Host.pointerEvents.clear()
            Host.finePointerCommits = true
            ready = null
            Headless.session(app) { ready = it }
            settle()
            assertEquals(true, ready)
            assertFalse("pointer-only headless wake must not call configure: ${Host.pointerEvents}",
                Host.pointerEvents.any { it.startsWith("configure ") })
            assertTrue("committed pointer-only wake produces a frame: ${Host.told}", "frame" in Host.told)
            assertTrue("pointer-only wake reports finePointer 6 before active: ${Host.pointerEvents}",
                Host.pointerEvents.indexOf("finePointer 6") in 0 until Host.pointerEvents.indexOf("dataActive false"))

            // Device changed (phone -> TV with mouse attached): sends combined configure report before active.
            config.uiMode = (previousUi and Configuration.UI_MODE_TYPE_MASK.inv()) or Configuration.UI_MODE_TYPE_TELEVISION
            Host.told.clear()
            Host.pointerEvents.clear()
            ready = null
            Headless.session(app) { ready = it }
            settle()
            assertEquals(true, ready)
            val cfgAt = Host.pointerEvents.indexOf("configure reduced=false tv=true finePointer=0")
            val tvActiveAt = Host.pointerEvents.indexOf("dataActive false")
            assertTrue("device-changed wake sends combined configure before active: ${Host.pointerEvents}",
                cfgAt in 0 until tvActiveAt && "finePointer 6" !in Host.pointerEvents)
        } finally {
            config.uiMode = previousUi
            Host.finePointerCommits = true
            shadow.removeInputDevice(21)
        }
    }

    @Test fun refusedConfigureDoesNotRecordLastDeviceAndRetriesUnchangedReport() {
        val app = RuntimeEnvironment.getApplication()
        val controller = start(Intent(Intent.ACTION_MAIN))
        settle()
        val reader = controller.get()
        val config = reader.resources.configuration
        val previousUi = config.uiMode
        val committedInitial = PointerWatch.lastDevice
        assertTrue("committed boot recorded PointerWatch.lastDevice", committedInitial != null)
        try {
            // Refuse a configuration change: Native.configure returns false so PointerWatch.lastDevice
            // is not recorded as the refused device, and repeating the exact same configuration retries it.
            Host.configureCommits = false
            Host.pointerEvents.clear()
            config.uiMode = (previousUi and Configuration.UI_MODE_TYPE_MASK.inv()) or Configuration.UI_MODE_TYPE_TELEVISION
            reader.onConfigurationChanged(Configuration(config))
            settle()
            assertEquals(
                listOf("configure reduced=false tv=true finePointer=0"),
                Host.pointerEvents.filter { !it.startsWith("frame") },
            )
            assertNull("refused configure must not record PointerWatch.lastDevice", PointerWatch.lastDevice)

            // Resending the exact same unchanged configuration retries Native.configure once the refusal clears.
            Host.configureCommits = true
            Host.pointerEvents.clear()
            reader.onConfigurationChanged(Configuration(config))
            settle()
            assertEquals(
                listOf("configure reduced=false tv=true finePointer=0"),
                Host.pointerEvents.filter { !it.startsWith("frame") },
            )
            assertEquals(true, PointerWatch.lastDevice?.tv)

            // Once accepted, sending the same configuration again is deduplicated.
            Host.pointerEvents.clear()
            reader.onConfigurationChanged(Configuration(config))
            settle()
            assertTrue(
                "accepted configure deduplicates unchanged resend: ${Host.pointerEvents}",
                Host.pointerEvents.none { it.startsWith("configure ") },
            )

            // Ownerless (main-thread) path also leaves PointerWatch.lastDevice unset on refusal and retries.
            Host.configureCommits = false
            config.uiMode = previousUi
            val phone = Device.read(app, config)
            assertFalse("refused main-thread tell returns false", phone.tell(0))
            assertNull("refused main-thread tell does not record lastDevice", PointerWatch.lastDevice)
            assertFalse("refused device is not treated as current", PointerWatch.isCurrent(phone))

            Host.configureCommits = true
            assertTrue("accepted main-thread tell returns true", phone.tell(0))
            assertEquals(phone, PointerWatch.lastDevice)
            assertTrue("accepted device is current", PointerWatch.isCurrent(phone))
        } finally {
            Host.configureCommits = true
            config.uiMode = previousUi
        }
    }

    @Test fun stylusAndTrackballCallbacksReportDistinctSecondaryPointerBits() {
        val manager = RuntimeEnvironment.getApplication().getSystemService(Context.INPUT_SERVICE) as InputManager
        val shadow = shadowOf(manager)
        val controller = start(Intent(Intent.ACTION_MAIN))
        settle()
        fun makeDevice(id: Int, name: String, sources: Int, external: Boolean): InputDevice =
            ShadowInputDevice.makeInputDeviceNamed(name).also {
                ReflectionHelpers.setField(it, "mId", id)
                ReflectionHelpers.setField(it, "mSources", sources)
                ReflectionHelpers.setField(it, "mIsExternal", external)
            }
        try {
            val stylus = makeDevice(31, "S Pen", InputDevice.SOURCE_STYLUS, external = false)
            val trackball = makeDevice(32, "Trackball", InputDevice.SOURCE_TRACKBALL, external = true)
            shadow.addInputDevice(stylus)
            Host.finePointers.clear()
            PointerWatch.onInputDeviceAdded(31)
            settle()
            assertEquals(listOf(Device.EXTRA_FINE), Host.finePointers.map { it.first })

            shadow.addInputDevice(trackball)
            Host.finePointers.clear()
            PointerWatch.onInputDeviceAdded(32)
            settle()
            assertEquals(listOf(Device.EXTRA_FINE or Device.EXTRA_HOVER), Host.finePointers.map { it.first })

            shadow.removeInputDevice(32)
            Host.finePointers.clear()
            PointerWatch.onInputDeviceRemoved(32)
            settle()
            assertEquals(listOf(Device.EXTRA_FINE), Host.finePointers.map { it.first })

            shadow.removeInputDevice(31)
            Host.finePointers.clear()
            PointerWatch.onInputDeviceRemoved(31)
            settle()
            assertEquals(listOf(0), Host.finePointers.map { it.first })
        } finally {
            shadow.removeInputDevice(31)
            shadow.removeInputDevice(32)
        }
    }

    @Test @Config(sdk = [34], shadows = [Host::class, Environment::class, DeviceTest.EnabledInputDevice::class, DeviceTest.LaggingValueAnimator::class])
    fun foregroundAnimatorDurationScaleChangeAppliesImmediatelyAndRegistersApi33Listener() {
        val app = RuntimeEnvironment.getApplication()
        val saved = try {
            android.provider.Settings.Global.getFloat(
                app.contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE,
            )
        } catch (_: android.provider.Settings.SettingNotFoundException) {
            null
        }
        val controller = start(Intent(Intent.ACTION_MAIN))
        settle()
        val reader = controller.get()
        try {
            val stopDurationField = ExactActivity::class.java.getDeclaredField("stopDurationScaleUpdates").apply {
                isAccessible = true
            }
            assertTrue("API 33+ onStart registers duration scale listener", stopDurationField.get(reader) != null)

            // Simulate Android 16 where the ContentObserver fires before WindowManagerService updates ValueAnimator.
            DeviceTest.LaggingValueAnimator.enabled = true
            Host.pointerEvents.clear()
            android.provider.Settings.Global.putFloat(
                app.contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 0f,
            )
            assertTrue("ValueAnimator still reports enabled while lagging", android.animation.ValueAnimator.areAnimatorsEnabled())
            val settingsObserver = ExactActivity::class.java.getDeclaredField("settings").apply {
                isAccessible = true
            }.get(reader) as android.database.ContentObserver
            settingsObserver.onChange(false)
            settle()
            assertEquals(
                listOf("configure reduced=true tv=false finePointer=0"),
                Host.pointerEvents.filter { !it.startsWith("frame") },
            )

            controller.pause().stop()
            settle()
            assertNull("API 33+ onStop unregisters duration scale listener", stopDurationField.get(reader))
        } finally {
            DeviceTest.LaggingValueAnimator.enabled = null
            if (saved == null) {
                android.provider.Settings.Global.putString(
                    app.contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, null,
                )
            } else {
                android.provider.Settings.Global.putFloat(
                    app.contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, saved,
                )
            }
        }
    }
}
