package dev.exact.canvas

import android.app.UiModeManager
import android.content.Context
import android.content.res.Configuration
import android.os.Build
import android.view.View
import android.view.accessibility.AccessibilityManager

/**
 * The device's settings as the app is told them (LLP 1115.001 D3.1): read whole, and told whole in one call
 * ([Native.configure]) before the host boots and again whenever one of them is not what was last told. exact2 does
 * with each what it has a door for (`host/painted/src/presenter/device.rs`).
 */
internal data class Device(
    /** Night mode. */
    val night: Boolean,
    /** The person's font scale (Settings, Display size and text). */
    val fontScale: Float,
    /** The first of the device's locales, a BCP 47 tag, and whether it is laid out right to left. */
    val locale: String,
    val rtl: Boolean,
    /** The 24-hour clock. */
    val hour24: Boolean,
    /** "Remove animations": the animator duration scale is 0. */
    val noAnimations: Boolean,
    /** Bold text: a font weight adjustment above 0. */
    val boldText: Boolean,
    /** High contrast: the system's contrast level above standard (Android 14), or high contrast text (Android 16). */
    val highContrast: Boolean,
    /** The screen is a finger's, and how far one moves before its touch is a drag, in dp (the system's touch slop). */
    val touch: Boolean,
    /** The device is a television (LLP 1115.001.003 D2): its UI mode's type, which a TV's launcher sets. */
    val tv: Boolean,
    val touchSlop: Float,
    /** Touch exploration is a proxy for a screen reader: 0 unknown, 1 off, 2 on (LLP 1039 D10). */
    val screenReader: Int,
    val orientation: Int,
    private val javaLocale: java.util.Locale = java.util.Locale.forLanguageTag(locale),
) {
    /** How the device writes a date and a time, computed lazily off the UI thread when [tell] runs on [Owner]. */
    val dates: String get() = cachedLocaleInfo(javaLocale, hour24).first
    /** The device's locale with the forced hour cycle as its `hc` keyword, computed lazily alongside [dates]. */
    val formatLocale: String get() = cachedLocaleInfo(javaLocale, hour24).second

    /** Primary input class matching `Device::primary_input`: 2 TV, 1 touch, 0 fine. */
    internal val inputClass: Int get() = inputClass(tv, touch)

    /** Tell exact2: on the thread that holds the host, or on any before it boots. Returns whether the report
     * committed without refusal, and records [PointerWatch.lastDevice] only on success. */
    fun tell(finePointer: Int, seq: Long = 0): Boolean {
        val (d, fl) = cachedLocaleInfo(javaLocale, hour24)
        val accepted = Native.configure(night, fontScale, locale, rtl, hour24, noAnimations, boldText, highContrast, touch, tv, touchSlop, d, fl, screenReader, orientation, finePointer)
        PointerWatch.finishDevice(this, accepted, seq)
        return accepted
    }

    companion object {
        /** Secondary pointer bits matching `exact_runner::Preferences::EXTRA_FINE` (2) and `EXTRA_HOVER` (4) (LLP 1069.000 D1). */
        internal const val EXTRA_FINE = 2
        internal const val EXTRA_HOVER = 4

        @Volatile private var localeCache: Triple<String, Boolean, Pair<String, String>>? = null

        private fun cachedLocaleInfo(device: java.util.Locale, hour24: Boolean): Pair<String, String> {
            val tag = device.toLanguageTag()
            localeCache?.let { if (it.first == tag && it.second == hour24) return it.third }
            val computed = dates(device, hour24) to formatLocale(device, hour24)
            localeCache = Triple(tag, hour24, computed)
            return computed
        }

        fun read(context: Context, config: Configuration = context.resources.configuration): Device {
            var contrast = false
            if (Build.VERSION.SDK_INT >= 34) contrast = (context.getSystemService(UiModeManager::class.java)?.contrast ?: 0f) > 0f
            if (Build.VERSION.SDK_INT >= 36) contrast = contrast || context.getSystemService(AccessibilityManager::class.java)?.isHighContrastTextEnabled == true
            val hour24 = android.text.format.DateFormat.is24HourFormat(context)
            val primaryLocale = config.locales.takeUnless { it.isEmpty }?.get(0) ?: context.resources.configuration.locales[0]
            val tv = tv(config)
            return Device(
                night = config.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES,
                fontScale = config.fontScale,
                locale = primaryLocale.toLanguageTag(),
                rtl = config.layoutDirection == View.LAYOUT_DIRECTION_RTL,
                hour24 = hour24,
                noAnimations = noAnimations(context),
                // Bold Text is Android 12's.
                boldText = Build.VERSION.SDK_INT >= 31 && config.fontWeightAdjustment.let { it != Configuration.FONT_WEIGHT_ADJUSTMENT_UNDEFINED && it > 0 },
                highContrast = contrast,
                touch = config.touchscreen == Configuration.TOUCHSCREEN_FINGER,
                tv = tv,
                touchSlop = android.view.ViewConfiguration.get(context).scaledTouchSlop / scale(context, config),
                orientation = orientation(context),
                screenReader = context.getSystemService(AccessibilityManager::class.java)?.let { if (it.isTouchExplorationEnabled) 2 else 1 } ?: 0,
                javaLocale = primaryLocale,
            )
        }

        /** Chrome derives the natural orientation from the rotated display bounds, including a logical size override. */
        @Suppress("DEPRECATION")
        fun orientation(context: Context): Int {
            val associated = if (Build.VERSION.SDK_INT >= 30) {
                try { context.display } catch (_: UnsupportedOperationException) { null }
            } else {
                context.getSystemService(android.view.WindowManager::class.java)?.defaultDisplay
            }
            val display = associated ?: context.getSystemService(android.hardware.display.DisplayManager::class.java)?.getDisplay(android.view.Display.DEFAULT_DISPLAY)
                ?: return 0
            val turns = display.rotation
            val size = android.graphics.Point()
            display.getRealSize(size)
            val naturalPortrait = if (turns % 2 == 0) size.y >= size.x else size.x >= size.y
            val kind = (turns + if (naturalPortrait) 0 else 1) % 4
            return 16 or (turns shl 2) or kind
        }

        /** Read "Remove animations" directly from `Settings.Global.ANIMATOR_DURATION_SCALE` so foreground
         * `ContentObserver` notifications do not observe a stale `ValueAnimator.areAnimatorsEnabled()` before
         * `WindowManagerService` propagates the new scale; fall back to `ValueAnimator` when the setting is unset. */
        internal fun noAnimations(context: Context): Boolean {
            val scale = try {
                android.provider.Settings.Global.getFloat(
                    context.contentResolver,
                    android.provider.Settings.Global.ANIMATOR_DURATION_SCALE,
                )
            } catch (_: android.provider.Settings.SettingNotFoundException) {
                return !android.animation.ValueAnimator.areAnimatorsEnabled()
            }
            return scale == 0f
        }

        /** Secondary pointing capability bits across enabled physical input devices (`InputManager`, LLP 1069.000 D1),
         * matching Chromium's `TouchDevice.availablePointerAndHoverTypes`: [EXTRA_FINE] | [EXTRA_HOVER] for a
         * touchpad, trackball, or external mouse; [EXTRA_FINE] alone (no hover) for a stylus. */
        fun finePointer(context: Context): Int {
            val manager = context.getSystemService(android.hardware.input.InputManager::class.java) ?: return 0
            var bits = 0
            for (id in manager.inputDeviceIds) {
                val d = manager.getInputDevice(id) ?: continue
                if (d.isVirtual || !d.isEnabled) continue
                if (
                    d.supportsSource(android.view.InputDevice.SOURCE_TOUCHPAD) ||
                    d.supportsSource(android.view.InputDevice.SOURCE_TRACKBALL) ||
                    (d.isExternal && (
                        d.supportsSource(android.view.InputDevice.SOURCE_MOUSE) ||
                        d.supportsSource(android.view.InputDevice.SOURCE_MOUSE_RELATIVE)
                    ))
                ) {
                    bits = bits or EXTRA_FINE or EXTRA_HOVER
                } else if (d.supportsSource(android.view.InputDevice.SOURCE_STYLUS)) {
                    bits = bits or EXTRA_FINE
                }
            }
            return bits
        }

        /** What the host reports beside the primary input (LLP 1069.000 D1): secondary pointer bits ([EXTRA_FINE],
         * [EXTRA_HOVER]) for enabled physical styluses, touchpads, trackballs, or external mice. A drive reads
         * nothing from the machine (LLP 1069.007 D2), and a television reports no secondary pointer (LLP 1115.001.003 D2). */
        fun reportsFinePointer(context: Context, tv: Boolean = tv(context)): Int =
            if (!agentCarried() && !tv) finePointer(context) else 0

        /** Tell the current device and fine-pointer readings together in one update on the calling thread. */
        fun tellCurrent(context: Context) {
            val device = read(context)
            device.tell(reportsFinePointer(context, device.tv))
        }

        /** Primary input class matching `Device::primary_input`: 2 TV, 1 touch, 0 fine. */
        internal fun inputClass(tv: Boolean, touch: Boolean) = if (tv) 2 else if (touch) 1 else 0
        internal fun inputClass(context: Context) = inputClass(
            tv(context),
            context.resources.configuration.touchscreen == Configuration.TOUCHSCREEN_FINGER,
        )

        /** The device is a television: its UI mode's type, which a TV's launcher sets (LLP 1115.001.003 D2). */
        fun tv(context: Context) = tv(context.resources.configuration)
        private fun tv(config: Configuration) =
            config.uiMode and Configuration.UI_MODE_TYPE_MASK == Configuration.UI_MODE_TYPE_TELEVISION

        /**
         * How many pixels a CSS pixel is: the display's density, except on a TV (LLP 1115.001.003 D6), where the page is
         * [TV_HEIGHT] CSS pixels tall, as Apple TV's is that many points, so an app's TV layout is the same on both.
         */
        fun scale(context: Context): Float = scale(context, context.resources.configuration)
        private fun scale(context: Context, config: Configuration): Float {
            val metrics = context.resources.displayMetrics
            if (!tv(config)) return metrics.density
            return minOf(metrics.widthPixels, metrics.heightPixels) / TV_HEIGHT
        }

        private const val TV_HEIGHT = 1080f

        /**
         * `exactTime().formatLocale` (LLP 1027.000.000): the device's locale with the hour cycle its clock keeps
         * ([hour24]: Settings' "Use 24-hour format", else the locale's) as its `hc` keyword, `-u-hc-h12` or
         * `-u-hc-h23`, where that differs from the locale's own preferred hour, as Apple's
         * `SessionFacts.currentFormatLocale` reads it. Empty, which the host reads as the locale, where the two agree
         * or the tag would pass the 64 characters the runner holds.
         */
        internal fun formatLocale(device: java.util.Locale, hour24: Boolean): String {
            // The `j` skeleton's hour letter outside a quoted literal: `h` or `K` is the 12-hour cycle (fr-CA's
            // `HH 'h'` is 24-hour).
            val regional = android.text.format.DateFormat.getBestDateTimePattern(device, "j")
            val twelve = regional.split('\'').filterIndexed { i, _ -> i % 2 == 0 }.any { part -> part.any { it == 'h' || it == 'K' } }
            if (regional.isEmpty() || hour24 != twelve) return ""
            val tag = java.util.Locale.Builder().setLocale(device).setUnicodeLocaleKeyword("hc", if (hour24) "h23" else "h12").build().toLanguageTag()
            return if (tag.length <= 64) tag else ""
        }

        /**
         * The lines `host/painted/src/paint/dates.rs` reads: the patterns Android's formatter picks for the locale for a
         * medium date, the time on the person's clock with and without seconds, and the two together; the day
         * periods, the zero digit, and the months' and weekdays' names, short and full, and the eras. ICU's, as a
         * Views app's `DateFormat` writes them.
         */
        private fun dates(device: java.util.Locale, hour24: Boolean): String {
            // An HTML value is a Gregorian date: written in the Gregorian calendar whatever the locale's own (a Thai
            // phone's is Buddhist), as Material's picker writes its headline.
            val locale = android.icu.util.ULocale.forLocale(device).setKeywordValue("calendar", "gregorian").toLocale()
            val best = { skeleton: String -> android.text.format.DateFormat.getBestDateTimePattern(locale, skeleton) }
            val clock = if (hour24) "Hm" else "hm"
            val symbols = android.icu.text.DateFormatSymbols(android.icu.util.GregorianCalendar(locale), locale)
            val format = android.icu.text.DateFormatSymbols.FORMAT
            val (short, full) = android.icu.text.DateFormatSymbols.ABBREVIATED to android.icu.text.DateFormatSymbols.WIDE
            // ICU counts weekdays from Sunday, at 1.
            val week = { names: Array<String> -> (2..8).map { names[(it - 1) % 7 + 1] } }
            val zero = android.icu.text.DecimalFormatSymbols.getInstance(locale).zeroDigit
            val lines = listOf(best("yMMMd"), best(clock), best(clock + "s"), best("yMMMd$clock"), best("yMMMd${clock}s")) +
                symbols.amPmStrings.take(2) + zero.toString() +
                symbols.getMonths(format, short).take(12) + symbols.getMonths(format, full).take(12) +
                symbols.getMonths(android.icu.text.DateFormatSymbols.STANDALONE, short).take(12) +
                symbols.getMonths(android.icu.text.DateFormatSymbols.STANDALONE, full).take(12) +
                week(symbols.getWeekdays(format, short)) + week(symbols.getWeekdays(format, full)) + symbols.eras.take(2)
            return lines.joinToString("\n")
        }
    }
}

/** Process-wide `InputManager` and application configuration subscriptions kept with the running host
 * (LLP 1069.000 D1) so foreground, stopped and headless wakes read current pointing devices and device classes. */
internal object PointerWatch : android.hardware.input.InputManager.InputDeviceListener {
    private var app: Context? = null
    private var manager: android.hardware.input.InputManager? = null
    private var configApp: Context? = null
    /** The last [Device] snapshot accepted by [Native.configure], shared by activities, headless wakes and
     * [PointerWatch]. Cleared when a commit is refused so the same or a later report is retried. */
    @Volatile internal var lastDevice: Device? = null
        private set
    @Volatile private var inFlightDevice: Device? = null
    private var inFlightSeq: Long = 0

    private val configWatch = object : android.content.ComponentCallbacks {
        override fun onConfigurationChanged(newConfig: Configuration) = configurationChanged(newConfig)
        @Deprecated("Deprecated in Android")
        override fun onLowMemory() {}
    }

    fun start(context: Context) {
        val application = context.applicationContext ?: context
        app = application
        if (agentCarried()) return
        if (configApp !== application) {
            configApp?.let { try { it.unregisterComponentCallbacks(configWatch) } catch (_: Exception) {} }
            application.registerComponentCallbacks(configWatch)
            configApp = application
        }
        val input = application.getSystemService(android.hardware.input.InputManager::class.java) ?: return
        if (manager === input) return
        manager?.let { try { it.unregisterInputDeviceListener(this) } catch (_: Exception) {} }
        input.registerInputDeviceListener(this, android.os.Handler(android.os.Looper.getMainLooper()))
        manager = input
    }

    @Synchronized internal fun beginDevice(device: Device): Long {
        inFlightDevice = device
        return ++inFlightSeq
    }

    @Synchronized internal fun finishDevice(device: Device, accepted: Boolean, seq: Long = 0) {
        if (seq == 0L || seq == inFlightSeq) inFlightDevice = null
        lastDevice = if (accepted) device else null
    }

    @Synchronized internal fun isCurrent(device: Device): Boolean =
        inFlightDevice == device || (inFlightDevice == null && lastDevice == device)

    @Synchronized internal fun currentDevice(): Device? = inFlightDevice ?: lastDevice

    override fun onInputDeviceAdded(id: Int) = report()
    override fun onInputDeviceRemoved(id: Int) = report()
    override fun onInputDeviceChanged(id: Int) = report()

    private fun configurationChanged(newConfig: Configuration) {
        if (!Exact.live || agentCarried()) return
        // While an activity is running, ExactActivity.onConfigurationChanged owns device, palette and window updates.
        if (Exact.reader?.get()?.nativeStarted == true) return
        val current = app ?: return
        val device = Device.read(current, newConfig)
        if (isCurrent(device)) return
        val pointer = Device.reportsFinePointer(current, device.tv)
        val owner = Exact.owner
        if (owner != null) owner.configure(device, pointer)
        else { device.tell(pointer); Exact.mainThreadTurned() }
    }

    private fun report() {
        if (!Exact.live || agentCarried()) return
        val reader = Exact.reader?.get()
        val runningReader = reader?.takeIf { it.nativeStarted }
        val current = runningReader ?: app ?: return
        val owner = Exact.owner
        val known = currentDevice()
        if (known == null || Device.inputClass(current) != known.inputClass) {
            val device = Device.read(current)
            val pointer = Device.reportsFinePointer(current, device.tv)
            if (owner != null) owner.configure(device, pointer)
            else {
                device.tell(pointer)
                if (runningReader != null) { runningReader.refreshView(); BackgroundAudio.reconcileOnMain() }
                else Exact.mainThreadTurned()
            }
            return
        }
        val bits = Device.reportsFinePointer(current)
        if (owner != null) owner.finePointer(bits)
        else if (Native.finePointer(bits)) Exact.mainThreadTurned()
    }

    @Synchronized internal fun resetForTests() {
        manager?.let { try { it.unregisterInputDeviceListener(this) } catch (_: Exception) {} }
        manager = null
        configApp?.let { try { it.unregisterComponentCallbacks(configWatch) } catch (_: Exception) {} }
        configApp = null
        app = null
        lastDevice = null
        inFlightDevice = null
        inFlightSeq = 0
    }
}
