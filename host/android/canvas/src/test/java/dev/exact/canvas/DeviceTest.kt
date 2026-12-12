package dev.exact.canvas

import android.content.Context
import android.content.res.Configuration
import android.hardware.display.DisplayManager
import android.hardware.input.InputManager
import android.provider.Settings
import android.view.InputDevice
import android.view.Surface
import java.util.Locale
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.shadows.ShadowDisplayManager
import org.robolectric.shadows.ShadowInputDevice
import org.robolectric.util.ReflectionHelpers
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.annotation.RealObject

/** `formatLocale` carries the hour cycle the person forces (LLP 1027.000.000), as Apple's does. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], manifest = Config.NONE, shadows = [DeviceTest.EnabledInputDevice::class])
class DeviceTest {
    /** Robolectric's null `IInputManager` proxy answers `false` for `isInputDeviceEnabled`; shadow `isEnabled` so tests control it. */
    @Implements(InputDevice::class)
    class EnabledInputDevice : ShadowInputDevice() {
        @RealObject lateinit var real: InputDevice
        @Implementation fun isEnabled(): Boolean = real.id !in disabled
        companion object { val disabled = HashSet<Int>() }
    }

    /** Simulates Android 16 where `ValueAnimator.areAnimatorsEnabled()` lags behind `Settings.Global.ANIMATOR_DURATION_SCALE`. */
    @Implements(android.animation.ValueAnimator::class)
    class LaggingValueAnimator : org.robolectric.shadows.ShadowValueAnimator() {
        companion object {
            @Volatile var enabled: Boolean? = null
            @JvmStatic @Implementation fun areAnimatorsEnabled(): Boolean =
                enabled ?: (android.animation.ValueAnimator.getDurationScale() != 0f)
        }
    }
    @Test fun orientationReadsTheContextsOwnDisplay() {
        val app = RuntimeEnvironment.getApplication()
        val id = ShadowDisplayManager.addDisplay("w800dp-h480dp-land-mdpi")
        try {
            val display = app.getSystemService(DisplayManager::class.java).getDisplay(id)
            shadowOf(display).setRotation(Surface.ROTATION_180)
            // Half a turn of a naturally wide display is landscape-secondary.
            assertEquals(16 or (2 shl 2) or 3, Device.orientation(app.createDisplayContext(display)))
        } finally {
            ShadowDisplayManager.removeDisplay(id)
        }
    }

    @Test fun touchExplorationIsTheScreenReaderProxy() {
        val context = RuntimeEnvironment.getApplication()
        val manager = context.getSystemService(android.view.accessibility.AccessibilityManager::class.java)
        val shadow = org.robolectric.Shadows.shadowOf(manager)
        for (enabled in listOf(false, true, false)) {
            shadow.setTouchExplorationEnabled(enabled)
            assertEquals(if (enabled) 2 else 1, Device.read(context).screenReader)
        }
    }
    @Test fun aClockTheLocaleKeepsAddsNoCycle() {
        assertEquals("", Device.formatLocale(Locale.US, hour24 = false))
        assertEquals("", Device.formatLocale(Locale.GERMANY, hour24 = true))
        // fr-CA's preferred hour is `HH 'h'`: the `h` is a literal.
        assertEquals("", Device.formatLocale(Locale.CANADA_FRENCH, hour24 = true))
    }

    @Test fun aForcedClockIsTheLocalesHourCycle() {
        assertEquals("en-US-u-hc-h23", Device.formatLocale(Locale.US, hour24 = true))
        assertEquals("de-DE-u-hc-h12", Device.formatLocale(Locale.GERMANY, hour24 = false))
        assertEquals("fr-CA-u-hc-h12", Device.formatLocale(Locale.CANADA_FRENCH, hour24 = false))
    }

    @Test fun aTagPastTheRunnersBoundIsTheLocale() {
        val long = Locale.forLanguageTag("en-US-x-" + List(7) { "abcdefgh" }.joinToString("-"))
        assertEquals("", Device.formatLocale(long, hour24 = true))
    }

    /** Settings' "Use 24-hour format" reaches the read, and unset is the locale's own clock. */
    @Test fun theSettingIsRead() {
        val context = RuntimeEnvironment.getApplication()
        RuntimeEnvironment.setQualifiers("en-rUS")
        Settings.System.putString(context.contentResolver, Settings.System.TIME_12_24, null)
        assertEquals("", Device.read(context).formatLocale)
        Settings.System.putString(context.contentResolver, Settings.System.TIME_12_24, "24")
        assertEquals("en-US-u-hc-h23", Device.read(context).formatLocale)
        Settings.System.putString(context.contentResolver, Settings.System.TIME_12_24, "12")
        assertEquals("", Device.read(context).formatLocale)
    }

    @Test fun tvReadsConfigurationUiModeWithoutSystemService() {
        val context = RuntimeEnvironment.getApplication()
        val config = context.resources.configuration
        val previous = config.uiMode
        try {
            config.uiMode = (previous and Configuration.UI_MODE_TYPE_MASK.inv()) or Configuration.UI_MODE_TYPE_NORMAL
            assertEquals(false, Device.tv(context))
            config.uiMode = (previous and Configuration.UI_MODE_TYPE_MASK.inv()) or Configuration.UI_MODE_TYPE_TELEVISION
            assertEquals(true, Device.tv(context))
            assertEquals(
                minOf(context.resources.displayMetrics.widthPixels, context.resources.displayMetrics.heightPixels) / 1080f,
                Device.scale(context),
                0.0001f,
            )
        } finally {
            config.uiMode = previous
        }
    }

    @Test fun finePointerReadsPhysicalMouseTouchpadTrackballAndStylus() {
        val context = RuntimeEnvironment.getApplication()
        val manager = context.getSystemService(Context.INPUT_SERVICE) as InputManager
        val shadow = shadowOf(manager)
        val hoverFine = Device.EXTRA_FINE or Device.EXTRA_HOVER
        assertEquals(0, Device.finePointer(context))
        fun makeDevice(id: Int, name: String, sources: Int, external: Boolean = false): InputDevice {
            val d = ShadowInputDevice.makeInputDeviceNamed(name)
            ReflectionHelpers.setField(d, "mId", id)
            ReflectionHelpers.setField(d, "mSources", sources)
            ReflectionHelpers.setField(d, "mIsExternal", external)
            return d
        }
        EnabledInputDevice.disabled.clear()
        // Virtual pointer (negative id) does not count as a physical fine pointer.
        val virtualMouse = makeDevice(-2, "Virtual Mouse", InputDevice.SOURCE_MOUSE, external = true)
        val virtualStylus = makeDevice(-3, "Virtual Stylus", InputDevice.SOURCE_STYLUS, external = false)
        shadow.addInputDevice(virtualMouse)
        shadow.addInputDevice(virtualStylus)
        try {
            assertEquals(0, Device.finePointer(context))
        } finally {
            shadow.removeInputDevice(-2)
            shadow.removeInputDevice(-3)
        }
        // An internal (non-external) mouse-only node does not report fine/hover on a touch-only phone,
        // even alongside a removable external mouse that comes and goes.
        val internalMouse = makeDevice(19, "Internal Mouse Node", InputDevice.SOURCE_MOUSE, external = false)
        val internalRel = makeDevice(18, "Internal Relative Mouse", InputDevice.SOURCE_MOUSE_RELATIVE, external = false)
        shadow.addInputDevice(internalMouse)
        shadow.addInputDevice(internalRel)
        try {
            assertEquals("internal mouse nodes alone", 0, Device.finePointer(context))
            val usbMouse = makeDevice(20, "Removable USB Mouse", InputDevice.SOURCE_MOUSE, external = true)
            shadow.addInputDevice(usbMouse)
            try {
                assertEquals("internal node alongside external mouse", hoverFine, Device.finePointer(context))
                // Television UI mode reports no secondary pointer even with an external mouse attached.
                val config = context.resources.configuration
                val prevUiMode = config.uiMode
                try {
                    config.uiMode = (prevUiMode and Configuration.UI_MODE_TYPE_MASK.inv()) or Configuration.UI_MODE_TYPE_TELEVISION
                    assertEquals("TV suppresses reportsFinePointer", 0, Device.reportsFinePointer(context))
                } finally {
                    config.uiMode = prevUiMode
                }
            } finally {
                shadow.removeInputDevice(20)
            }
            assertEquals("internal node after removing external mouse", 0, Device.finePointer(context))
        } finally {
            shadow.removeInputDevice(19)
            shadow.removeInputDevice(18)
        }
        // Touchpads, trackballs, and external mice report EXTRA_FINE | EXTRA_HOVER;
        // styluses (internal, external, Bluetooth) report EXTRA_FINE without hover.
        for ((id, name, src, external, expected) in listOf(
            listOf(21, "USB Mouse", InputDevice.SOURCE_MOUSE, true, hoverFine),
            listOf(22, "Built-in Trackpad", InputDevice.SOURCE_TOUCHPAD, false, hoverFine),
            listOf(24, "Built-in Trackpad + Mouse", InputDevice.SOURCE_TOUCHPAD or InputDevice.SOURCE_MOUSE, false, hoverFine),
            listOf(23, "Relative Mouse", InputDevice.SOURCE_MOUSE_RELATIVE, true, hoverFine),
            listOf(25, "Built-in Trackball", InputDevice.SOURCE_TRACKBALL, false, hoverFine),
            listOf(26, "External Trackball", InputDevice.SOURCE_TRACKBALL, true, hoverFine),
            listOf(27, "Internal Stylus", InputDevice.SOURCE_STYLUS, false, Device.EXTRA_FINE),
            listOf(28, "External Stylus", InputDevice.SOURCE_STYLUS, true, Device.EXTRA_FINE),
            listOf(29, "Bluetooth Stylus", InputDevice.SOURCE_BLUETOOTH_STYLUS, true, Device.EXTRA_FINE),
        )) {
            val deviceId = id as Int
            val label = name as String
            val want = expected as Int
            shadow.addInputDevice(makeDevice(deviceId, label, src as Int, external = external as Boolean))
            try {
                assertEquals(label, want, Device.finePointer(context))
                // Disabling the sole secondary pointer while it remains listed clears the reading.
                EnabledInputDevice.disabled.add(deviceId)
                assertEquals("$label disabled", 0, Device.finePointer(context))
                EnabledInputDevice.disabled.remove(deviceId)
                assertEquals("$label re-enabled", want, Device.finePointer(context))
                // Television suppresses both stylus and hovering pointers.
                val config = context.resources.configuration
                val prevUiMode = config.uiMode
                try {
                    config.uiMode = (prevUiMode and Configuration.UI_MODE_TYPE_MASK.inv()) or Configuration.UI_MODE_TYPE_TELEVISION
                    assertEquals("$label suppressed on TV", 0, Device.reportsFinePointer(context))
                } finally {
                    config.uiMode = prevUiMode
                }
            } finally {
                EnabledInputDevice.disabled.remove(deviceId)
                shadow.removeInputDevice(deviceId)
            }
            assertEquals(0, Device.finePointer(context))
        }
        // Stylus + trackball combines to fine + hover; removing trackball leaves fine without hover.
        shadow.addInputDevice(makeDevice(30, "S Pen", InputDevice.SOURCE_STYLUS, external = false))
        shadow.addInputDevice(makeDevice(31, "USB Trackball", InputDevice.SOURCE_TRACKBALL, external = true))
        try {
            assertEquals(hoverFine, Device.finePointer(context))
            shadow.removeInputDevice(31)
            assertEquals(Device.EXTRA_FINE, Device.finePointer(context))
        } finally {
            shadow.removeInputDevice(30)
            shadow.removeInputDevice(31)
        }
    }

    @Test @Config(sdk = [34], shadows = [DeviceTest.LaggingValueAnimator::class])
    fun noAnimationsReadsAnimatorDurationScaleSettingDirectlyEvenWhenValueAnimatorLags() {
        val context = RuntimeEnvironment.getApplication()
        val saved = try {
            Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE)
        } catch (_: Settings.SettingNotFoundException) {
            null
        }
        try {
            // Simulate Android 16 where Settings.Global changed to 0f before ValueAnimator's cached scale propagated.
            LaggingValueAnimator.enabled = true
            Settings.Global.putFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 0f)
            assertEquals(true, android.animation.ValueAnimator.areAnimatorsEnabled())
            assertEquals(true, Device.read(context).noAnimations)

            // And the reverse: setting restored to 1f before ValueAnimator re-enables.
            LaggingValueAnimator.enabled = false
            Settings.Global.putFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f)
            assertEquals(false, android.animation.ValueAnimator.areAnimatorsEnabled())
            assertEquals(false, Device.read(context).noAnimations)

            // Unset setting falls back to ValueAnimator.areAnimatorsEnabled().
            Settings.Global.putString(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, null)
            assertEquals(true, Device.read(context).noAnimations)
            LaggingValueAnimator.enabled = true
            assertEquals(false, Device.read(context).noAnimations)
        } finally {
            LaggingValueAnimator.enabled = null
            if (saved == null) {
                Settings.Global.putString(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, null)
            } else {
                Settings.Global.putFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, saved)
            }
        }
    }
}
