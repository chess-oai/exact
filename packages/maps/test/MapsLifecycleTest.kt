package dev.exact.canvas

import android.content.Context
import android.os.Bundle
import android.view.View
import com.google.android.gms.maps.*
import com.google.android.gms.maps.model.*
import exact.maps.MapsModule
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadow.api.Shadow
import org.robolectric.shadows.ShadowLog
import org.robolectric.util.ReflectionHelpers.ClassParameter
import java.io.File

/** Run the package and hosted lifecycle; replace only the SDK's remote map with a saved camera. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [31], manifest = Config.NONE,
    shadows = [MapsLifecycleTest.Engine::class, MapsLifecycleTest.MapSdk::class, MapsLifecycleTest.MarkerShadow::class, MapsLifecycleTest.MapSurface::class, MapsLifecycleTest.Updates::class, MapsLifecycleTest.Icons::class, MapsLifecycleTest.OptionsShadow::class],
    instrumentedPackages = ["com.google.android.gms.maps", "dev.exact.canvas.Native"])
class MapsLifecycleTest {
    @Implements(Native::class)
    class Engine {
        companion object {
            var agent = false
            var otaRoot: String? = null
            var packageAssetProvider: ((String) -> String?)? = null
            val assetRequests = mutableListOf<String>()
            val journal = mutableListOf<String>()
            @Implementation @JvmStatic fun __staticInitializer__() {}
            @Implementation @JvmStatic fun underAgent(name: String) = agent
            @Implementation @JvmStatic fun journal(line: String) { journal.add(line) }
            @Implementation @JvmStatic fun assetRoot(): String? = otaRoot
            @Implementation @JvmStatic fun packageAsset(path: String): String? {
                assetRequests.add(path)
                return packageAssetProvider?.invoke(path)
            }
        }
    }

    @Implements(BitmapDescriptorFactory::class)
    class Icons {
        companion object {
            val bitmaps = java.util.IdentityHashMap<BitmapDescriptor, android.graphics.Bitmap>()
            var fromBitmapCalls = 0
            var defaultMarkerCalls = 0
            var onFromBitmap: ((android.graphics.Bitmap) -> Unit)? = null
            val defaultIcon: BitmapDescriptor by lazy { Shadow.newInstanceOf(BitmapDescriptor::class.java) }
            fun reset() {
                bitmaps.clear()
                fromBitmapCalls = 0
                defaultMarkerCalls = 0
                onFromBitmap = null
            }
            @Implementation @JvmStatic fun fromBitmap(image: android.graphics.Bitmap): BitmapDescriptor {
                fromBitmapCalls++
                onFromBitmap?.invoke(image)
                return Shadow.newInstanceOf(BitmapDescriptor::class.java).also { bitmaps[it] = image }
            }
            @Implementation @JvmStatic fun defaultMarker(): BitmapDescriptor {
                defaultMarkerCalls++
                return defaultIcon
            }
        }
    }

    @Implements(MarkerOptions::class)
    class OptionsShadow {
        @org.robolectric.annotation.RealObject lateinit var real: MarkerOptions
        var contentDesc: String? = null
        @Implementation fun contentDescription(desc: String?): MarkerOptions {
            contentDesc = desc
            return real
        }
    }

    companion object {
        fun resetSharedState() {
            Engine.agent = false
            Engine.otaRoot = null
            Engine.packageAssetProvider = null
            Engine.assetRequests.clear()
            Engine.journal.clear()
            Icons.reset()
            MapsModule.hatch = null
            MapSurface.constructions = 0
            ShadowLog.clear()
        }
    }

    @Before fun resetState() = resetSharedState()

    @After fun restoreState() = resetSharedState()

    @Implements(Marker::class)
    class MarkerShadow {
        var tagVal: Any? = null
        var pos = LatLng(0.0, 0.0)
        var titleVal: String? = null
        var contentDescVal: String? = null
        var zIndexVal = 0f
        var iconVal: BitmapDescriptor? = null
        var anchorU = 0.5f
        var anchorV = 1.0f
        var infoAnchorU = 0.5f
        var infoAnchorV = 0.0f
        var removed = false
        var infoWindowOps = 0
        @Implementation fun setTag(t: Any?) { tagVal = t }
        @Implementation fun getTag() = tagVal
        @Implementation fun setPosition(p: LatLng) { pos = p }
        @Implementation fun getPosition() = pos
        @Implementation fun setTitle(t: String?) { titleVal = t }
        @Implementation fun getTitle() = titleVal
        @Implementation fun setZIndex(z: Float) { zIndexVal = z }
        @Implementation fun getZIndex() = zIndexVal
        @Implementation fun setIcon(i: BitmapDescriptor?) { iconVal = i }
        @Implementation fun setAnchor(u: Float, v: Float) { anchorU = u; anchorV = v }
        @Implementation fun setInfoWindowAnchor(u: Float, v: Float) { infoAnchorU = u; infoAnchorV = v }
        @Implementation fun showInfoWindow() { infoWindowOps++ }
        @Implementation fun hideInfoWindow() { infoWindowOps++ }
        @Implementation fun remove() { removed = true }
    }

    @Implements(GoogleMap::class)
    class MapSdk {
        var camera = CameraPosition(LatLng(0.0, 0.0), 0f, 0f, 0f)
        var moves = 0
        var currentMapType = GoogleMap.MAP_TYPE_NORMAL
        var mapTypeWrites = 0
        val markers = mutableListOf<Marker>()
        val tileOverlays = mutableListOf<TileOverlayOptions>()
        var markerClickListener: GoogleMap.OnMarkerClickListener? = null
        @Implementation fun getCameraPosition() = camera
        @Implementation fun getMapType() = currentMapType
        @Implementation fun setMapType(type: Int) { currentMapType = type; mapTypeWrites++ }
        @Implementation fun addTileOverlay(options: TileOverlayOptions): TileOverlay? {
            tileOverlays.add(options)
            return null
        }
        @Implementation fun addMarker(options: MarkerOptions): Marker = Shadow.newInstanceOf(Marker::class.java).also {
            val shadow = Shadow.extract<MarkerShadow>(it)
            shadow.pos = options.position
            shadow.titleVal = options.title
            shadow.contentDescVal = Shadow.extract<OptionsShadow>(options).contentDesc
            shadow.zIndexVal = options.zIndex
            shadow.iconVal = options.icon
            shadow.anchorU = options.anchorU
            shadow.anchorV = options.anchorV
            shadow.infoAnchorU = options.infoWindowAnchorU
            shadow.infoAnchorV = options.infoWindowAnchorV
            markers.add(it)
        }
        @Implementation fun moveCamera(update: CameraUpdate) {
            camera = Updates.changes.getValue(update)(camera); moves++
        }
        @Implementation fun animateCamera(update: CameraUpdate) = moveCamera(update)
        @Implementation fun setOnMarkerClickListener(listener: GoogleMap.OnMarkerClickListener?) { markerClickListener = listener }
        @Implementation fun setOnMapClickListener(listener: GoogleMap.OnMapClickListener?) {}
        @Implementation fun setOnCameraIdleListener(listener: GoogleMap.OnCameraIdleListener?) {}
    }

    @Implements(CameraUpdateFactory::class)
    class Updates {
        companion object {
            val changes = java.util.IdentityHashMap<CameraUpdate, (CameraPosition) -> CameraPosition>()
            private fun update(change: (CameraPosition) -> CameraPosition) = Shadow.newInstanceOf(CameraUpdate::class.java).also { changes[it] = change }
            @Implementation @JvmStatic fun newLatLngZoom(p: LatLng, z: Float) = update { CameraPosition(p, z, it.tilt, it.bearing) }
            @Implementation @JvmStatic fun newCameraPosition(p: CameraPosition) = update { p }
            @Implementation @JvmStatic fun newLatLng(p: LatLng) = update { CameraPosition(p, it.zoom, it.tilt, it.bearing) }
            @Implementation @JvmStatic fun zoomTo(z: Float) = update { CameraPosition(it.target, z, it.tilt, it.bearing) }
        }
    }

    @Implements(MapView::class)
    class MapSurface : org.robolectric.shadows.ShadowViewGroup() {
        companion object {
            var constructions = 0
        }
        val map = Shadow.newInstanceOf(GoogleMap::class.java)
        val sdk: MapSdk get() = Shadow.extract(map)
        var constructedWithOptions = false
        var options: GoogleMapOptions? = null
        var created = 0
        var started = 0
        var resumed = 0
        var paused = 0
        var stopped = 0
        var destroyed = 0
        @Implementation fun __constructor__(context: Context) {
            constructions++
            constructedWithOptions = false
            options = null
            Shadow.invokeConstructor(MapView::class.java, realView, ClassParameter.from(Context::class.java, context))
        }
        @Implementation fun __constructor__(context: Context, options: GoogleMapOptions?) {
            constructions++
            constructedWithOptions = true
            this.options = options
            Shadow.invokeConstructor(
                MapView::class.java,
                realView,
                ClassParameter.from(Context::class.java, context),
                ClassParameter.from(GoogleMapOptions::class.java, options),
            )
        }
        @Implementation fun onCreate(state: Bundle?) {
            created++
            state?.getParcelable<CameraPosition>("camera")?.let { sdk.camera = it }
        }
        @Implementation fun getMapAsync(callback: OnMapReadyCallback) { callback.onMapReady(map) }
        @Implementation fun onSaveInstanceState(state: Bundle) { state.putParcelable("camera", sdk.camera) }
        @Implementation fun onStart() { started++ }
        @Implementation fun onResume() { resumed++ }
        @Implementation fun onPause() { paused++ }
        @Implementation fun onStop() { stopped++ }
        @Implementation fun onDestroy() { destroyed++ }
    }

    internal class Fixture(private val hasApiKey: Boolean = true) {
        val controller = Robolectric.buildActivity(android.app.Activity::class.java).setup()
        val activity = controller.get()
        val module: MapsModule
        val events = mutableListOf<Pair<String, String>>()
        var current: MapSurface? = null
        init {
            val config = JSONObject()
            if (hasApiKey) {
                activity.applicationInfo.metaData = Bundle().apply { putString("com.google.android.geo.API_KEY", "test-not-a-key") }
                config.put("apiKey", "test-not-a-key")
            }
            module = MapsModule(ExtensionContext(activity, "maps", config))
        }
        fun surfaceOf(view: View): MapSurface? {
            val mapView = view as? MapView ?: (view as? android.view.ViewGroup)?.takeIf { it.childCount == 1 }?.getChildAt(0) as? MapView
            return mapView?.let { Shadow.extract(it) }
        }
        fun loads(): Int = events.count { it.first == "load" }
        val adapter = object : NativeModule {
            override fun create(context: Context, props: JSONObject): View =
                module.view("exact-map", "1", "map", context, props) { kind, text -> events.add(kind to text) }.also {
                    current = surfaceOf(it)
                }
            override fun update(view: View, props: JSONObject) {
                module.update(view, props)
                current = surfaceOf(view)
            }
            override fun lifecycle(view: View, event: ViewLifecycle, state: Bundle?) = module.viewLifecycle(view, event, state)
            override fun destroy(view: View) = module.destroyView(view)
        }
        fun host(state: Bundle? = null) = Natives(activity, { File(".") }, mapOf("map" to adapter)).also {
            it.lifecycle.restore(state)
            it.lifecycle.event(ViewLifecycle.START); it.lifecycle.event(ViewLifecycle.RESUME)
        }
        fun show(host: Natives, zoom: Number? = null, latitude: Double = 1.0, longitude: Double = 2.0, decimalJson: Boolean = false, extra: Map<String, String> = emptyMap()) {
            val props = JSONObject().put("latitude", latitude).put("longitude", longitude)
            zoom?.let { props.put("zoomLevel", it) }
            for ((k, v) in extra) props.put(k, v)
            val json = if (decimalJson) "{\"latitude\":$latitude,\"longitude\":$longitude,\"zoomLevel\":$zoom}" else props.toString()
            val row = JSONObject().put("module", "map").put("slot", 2).put("generation", 3).put("props", json)
            host.ensure(7, 2, 200, 300, row.toString(), 0)
        }
        fun finish(host: Natives) { host.destroyAll(); controller.pause().stop().destroy() }
    }

    @Test fun aMapReservesItsPanBeforeTheScrollerCanIntercept() {
        val f = Fixture()
        val host = f.host()
        f.show(host)
        val map = host.taker(7, 2, 3, 0L)!!
        map.setOnTouchListener { _, _ -> true }
        val down = android.view.MotionEvent.obtain(100, 100, 0, 50f, 50f, 0)
        assertTrue(map.dispatchTouchEvent(down))
        down.recycle()
        assertTrue(host.keeps)
        f.finish(host)
    }

    @Test fun backgroundAndReturnPreserveThePersonsCamera() {
        val f = Fixture()
        val host = f.host()
        f.show(host)
        assertEquals(12f, f.current!!.sdk.camera.zoom)
        assertEquals(LatLng(1.0, 2.0), f.current!!.sdk.camera.target)
        val panned = CameraPosition(LatLng(40.0, 50.0), 17f, 30f, 45f)
        f.current!!.sdk.camera = panned
        host.lifecycle.event(ViewLifecycle.PAUSE); host.lifecycle.event(ViewLifecycle.STOP)
        val state = host.lifecycle.save()
        host.destroyAll()
        val next = f.host(state)
        f.show(next)
        assertEquals(panned, f.current!!.sdk.camera)
        assertEquals(0, f.current!!.sdk.moves)
        f.finish(next)
    }

    @Test fun activityRecreationPreservesTheCameraAndAppliesOnlyChangedProps() {
        for (change in listOf("none", "zoom", "latitude", "longitude", "both", "centre+zoom")) {
            val f = Fixture()
            val host = f.host()
            f.show(host, zoom = 12)
            val panned = CameraPosition(LatLng(40.0, 50.0), 17f, 30f, 45f)
            f.current!!.sdk.camera = panned
            val state = host.lifecycle.save()
            // A fresh activity and module must recover the comparison from the bundle, not live memory.
            f.finish(host)
            val next = Fixture()
            val restored = next.host(state)
            next.show(restored, zoom = if (change in listOf("zoom", "centre+zoom")) 14 else 12,
                latitude = if (change in listOf("latitude", "both", "centre+zoom")) 3.0 else 1.0,
                longitude = if (change in listOf("longitude", "both", "centre+zoom")) 4.0 else 2.0)
            val camera = next.current!!.sdk.camera
            assertEquals(LatLng(if (change in listOf("latitude", "both", "centre+zoom")) 3.0 else 40.0,
                if (change in listOf("longitude", "both", "centre+zoom")) 4.0 else 50.0), camera.target)
            assertEquals(if (change in listOf("zoom", "centre+zoom")) 14f else panned.zoom, camera.zoom)
            assertEquals(panned.tilt, camera.tilt)
            assertEquals(panned.bearing, camera.bearing)
            assertEquals(if (change == "none") 0 else 1, next.current!!.sdk.moves)
            next.finish(restored)
        }
    }

    @Test fun integerCameraValuesRestoredFromJsonDoNotMoveTheMap() {
        val f = Fixture()
        val host = f.host()
        f.show(host, zoom = 12.0)
        val panned = CameraPosition(LatLng(40.0, 50.0), 17f, 30f, 45f)
        f.current!!.sdk.camera = panned
        val state = host.lifecycle.save()
        // Android's JSON writer omits the decimal part of whole numbers; the JVM JSON library need not.
        state.getBundle(state.keySet().single())!!.putString("exact.maps.cameraProps",
            "{\"latitude\":1,\"longitude\":2,\"zoomLevel\":12}")
        f.finish(host)
        val next = Fixture()
        val restored = next.host(state)
        next.show(restored, zoom = 12.0, decimalJson = true)
        assertEquals(panned, next.current!!.sdk.camera)
        assertEquals(0, next.current!!.sdk.moves)
        next.finish(restored)
    }

    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Test fun badgeColorsNamesCacheKeysAndBitmapsAdaptToSchemeAndSelection() {
        val ld = exact.maps.BadgeStyle.parseCssColor("light-dark(#eef2ff, #1e1b4b)")
        assertNotNull(ld)
        assertEquals(0xFFEEF2FF.toInt(), ld!!.resolve(night = false))
        assertEquals(0xFF1E1B4B.toInt(), ld.resolve(night = true))
        assertEquals(0x80112233.toInt(), exact.maps.BadgeStyle.parseCssColor("#11223380")!!.resolve(false))
        assertEquals(0xFF112233.toInt(), exact.maps.BadgeStyle.parseCssColor("rgb(17, 34, 51)")!!.resolve(false))
        assertNull(exact.maps.BadgeStyle.parseCssColor("not-a-color"))
        assertNull(exact.maps.BadgeStyle.parseCssColor("light-dark(#fff)"))

        assertEquals("Ocean View Loft, $249", exact.maps.BadgeStyle.accessibleName("Ocean View Loft", "$249", "m1"))
        assertEquals("$249", exact.maps.BadgeStyle.accessibleName("$249", "$249", "m1"))
        assertEquals("$249", exact.maps.BadgeStyle.accessibleName(null, "  $249\n", "m1"))
        assertEquals("m1", exact.maps.BadgeStyle.accessibleName(null, "   ", "m1"))

        val defaultBadge = exact.maps.BadgeSpec("$249", exact.maps.BadgeColorsSpec(null, null, null), null)
        val lightKey = exact.maps.BadgeStyle.resolveKey(defaultBadge, selected = false, night = false, density = 2f, fontScale = 1f)
        val darkKey = exact.maps.BadgeStyle.resolveKey(defaultBadge, selected = false, night = true, density = 2f, fontScale = 1f)
        val selKey = exact.maps.BadgeStyle.resolveKey(defaultBadge, selected = true, night = false, density = 2f, fontScale = 1f)
        val bigFontKey = exact.maps.BadgeStyle.resolveKey(defaultBadge, selected = false, night = false, density = 2f, fontScale = 1.4f)
        assertNotEquals(lightKey, darkKey)
        assertNotEquals(lightKey, selKey)
        assertNotEquals(lightKey, bigFontKey)
        assertNotEquals(lightKey.bg, darkKey.bg)
        assertNotEquals(lightKey.bg, selKey.bg)

        // Authored resting colors stay intact when selected with no explicit selected override (ring border instead).
        val authored = exact.maps.BadgeSpec("$18", exact.maps.BadgeColorsSpec(ld, null, null), null)
        val authoredRest = exact.maps.BadgeStyle.resolveKey(authored, selected = false, night = false, density = 2f, fontScale = 1f)
        val authoredSel = exact.maps.BadgeStyle.resolveKey(authored, selected = true, night = false, density = 2f, fontScale = 1f)
        assertEquals(authoredRest.bg, authoredSel.bg)
        assertEquals(2f, authoredSel.borderWidthDp)

        val lightBmp = exact.maps.BadgeStyle.renderBitmap(lightKey)
        val darkBmp = exact.maps.BadgeStyle.renderBitmap(darkKey)
        val selBmp = exact.maps.BadgeStyle.renderBitmap(selKey)
        assertTrue("touch width >= 48dp", lightBmp.bitmap.width >= 96)
        assertTrue("touch height >= 48dp", lightBmp.bitmap.height >= 96)
        val cx = lightBmp.bitmap.width / 2
        val cy = lightBmp.bitmap.height / 2
        assertNotEquals("light vs dark pill center differs", lightBmp.bitmap.getPixel(cx, cy), darkBmp.bitmap.getPixel(cx, cy))
        assertNotEquals("unselected vs selected pill center differs", lightBmp.bitmap.getPixel(cx, cy), selBmp.bitmap.getPixel(cx, cy))
    }

    @Test fun appleStylePropsLeaveAndroidMapMarkersCameraAndTypeUnchanged() {
        val base = mapOf("markers" to """[{"id":"ferry","latitude":37.7955,"longitude":-122.3937,"title":"Ferry Building"}]""", "selected" to "ferry")
        fun snap(sdk: MapSdk) = Triple(sdk.camera, sdk.mapTypeWrites,
            sdk.markers.filterNot { Shadow.extract<MarkerShadow>(it).removed }.map { Triple(it.tag, it.position, it.title) })
        val plain = Fixture()
        val plainHost = plain.host()
        plain.show(plainHost, zoom = 15, latitude = 37.7946, longitude = -122.404, extra = base)
        val expected = snap(plain.current!!.sdk)
        assertEquals(0, expected.second)
        assertEquals(listOf(Triple<Any?, LatLng, String?>("ferry", LatLng(37.7955, -122.3937), "Ferry Building")), expected.third)
        plain.finish(plainHost)
        val styled = Fixture()
        val styledHost = styled.host()
        styled.show(styledHost, zoom = 15, latitude = 37.7946, longitude = -122.404, extra = base + mapOf("apple.mapType" to "satellite", "apple.emphasisStyle" to "muted"))
        val sdk = styled.current!!.sdk
        assertEquals(expected, snap(sdk))
        val marker = sdk.markers.single()
        val opsBefore = Shadow.extract<MarkerShadow>(marker).infoWindowOps
        assertTrue(opsBefore > 0)
        styled.show(styledHost, zoom = 15, latitude = 37.7946, longitude = -122.404, extra = base + mapOf("apple.mapType" to "hybrid", "apple.emphasisStyle" to "muted"))
        assertEquals(expected, snap(sdk))
        assertSame(marker, sdk.markers.single())
        assertEquals(opsBefore, Shadow.extract<MarkerShadow>(marker).infoWindowOps)
        assertEquals(1, sdk.moves)
        styled.finish(styledHost)
    }

    @Test fun androidMapIdPassesGoogleMapOptionsAtCreationAndRefusesRuntimeChanges() {
        val base = mapOf("markers" to """[{"id":"ferry","latitude":37.7955,"longitude":-122.3937,"title":"Ferry Building"}]""")
        fun mapIdLogs() = ShadowLog.getLogsForTag("exact").map { it.msg }.filter { "android.mapId" in it }
        fun mapIdJournal() = Engine.journal.filter { "android.mapId" in it }

        // Unset and blank android.mapId leave MapView(context) untouched (no GoogleMapOptions).
        for (extra in listOf(emptyMap(), mapOf("android.mapId" to ""), mapOf("android.mapId" to "   "))) {
            val f = Fixture()
            val host = f.host()
            f.show(host, zoom = 15, latitude = 37.7946, longitude = -122.404, extra = base + extra)
            assertFalse(f.current!!.constructedWithOptions)
            assertNull(f.current!!.options)
            assertEquals(0, mapIdJournal().size)
            assertEquals(0, mapIdLogs().size)
            f.finish(host)
        }

        // Authored android.mapId passes GoogleMapOptions().mapId(id) at creation.
        val f = Fixture()
        val host = f.host()
        f.show(host, zoom = 15, latitude = 37.7946, longitude = -122.404, extra = base + mapOf("android.mapId" to "8e0a97af9386fef"))
        assertTrue(f.current!!.constructedWithOptions)
        assertEquals("8e0a97af9386fef", f.current!!.options?.mapId)
        val viewBefore = host.taker(7, 2, 3, 0L)!!
        val sdk = f.current!!.sdk
        val markerBefore = sdk.markers.single()
        val cameraBefore = sdk.camera
        assertEquals(0, mapIdJournal().size)
        assertEquals(0, mapIdLogs().size)

        // Changing android.mapId after creation refuses with one journal/log line and preserves MapView, camera, and markers.
        f.show(host, zoom = 15, latitude = 37.7946, longitude = -122.404, extra = base + mapOf("android.mapId" to "other-map-id"))
        assertSame(viewBefore, host.taker(7, 2, 3, 0L))
        assertEquals(cameraBefore, sdk.camera)
        assertSame(markerBefore, sdk.markers.single())
        assertEquals(1, mapIdJournal().size)
        assertEquals(1, mapIdLogs().size)

        // Repeated renders with the same rejected ID stay quiet while still applying valid camera changes.
        f.show(host, zoom = 16, latitude = 37.7946, longitude = -122.404, extra = base + mapOf("android.mapId" to "other-map-id"))
        assertSame(viewBefore, host.taker(7, 2, 3, 0L))
        assertEquals(16f, sdk.camera.zoom)
        assertSame(markerBefore, sdk.markers.single())
        assertEquals(1, mapIdJournal().size)
        assertEquals(1, mapIdLogs().size)

        // Reverting to the creation ID is quiet; each new rejected ID (A -> B -> A -> C -> D -> unset) produces one diagnostic.
        f.show(host, zoom = 16, latitude = 37.7946, longitude = -122.404, extra = base + mapOf("android.mapId" to "8e0a97af9386fef"))
        assertEquals(1, mapIdJournal().size)
        assertEquals(1, mapIdLogs().size)
        f.show(host, zoom = 16, latitude = 37.7946, longitude = -122.404, extra = base + mapOf("android.mapId" to "third-map-id"))
        assertEquals(2, mapIdJournal().size)
        assertEquals(2, mapIdLogs().size)
        f.show(host, zoom = 17, latitude = 37.7946, longitude = -122.404, extra = base + mapOf("android.mapId" to "third-map-id"))
        assertEquals(17f, sdk.camera.zoom)
        assertEquals(2, mapIdJournal().size)
        assertEquals(2, mapIdLogs().size)
        f.show(host, zoom = 17, latitude = 37.7946, longitude = -122.404, extra = base + mapOf("android.mapId" to "fourth-map-id"))
        assertEquals(3, mapIdJournal().size)
        assertEquals(3, mapIdLogs().size)
        f.show(host, zoom = 17, latitude = 37.7946, longitude = -122.404, extra = base)
        f.show(host, zoom = 17, latitude = 37.7946, longitude = -122.404, extra = base + mapOf("android.mapId" to "   "))
        assertSame(viewBefore, host.taker(7, 2, 3, 0L))
        assertSame(markerBefore, sdk.markers.single())
        assertEquals(4, mapIdJournal().size)
        assertEquals(4, mapIdLogs().size)
        f.finish(host)

        // Setting android.mapId after an unstyled creation, or clearing it after an authored creation, also refuses once.
        for ((initial, later) in listOf(
            emptyMap<String, String>() to mapOf("android.mapId" to "late-id"),
            mapOf("android.mapId" to "initial-id") to emptyMap(),
        )) {
            Engine.journal.clear()
            ShadowLog.clear()
            val g = Fixture()
            val gHost = g.host()
            g.show(gHost, zoom = 15, extra = base + initial)
            val v = gHost.taker(7, 2, 3, 0L)!!
            assertEquals(0, mapIdJournal().size)
            g.show(gHost, zoom = 15, extra = base + later)
            assertSame(v, gHost.taker(7, 2, 3, 0L))
            assertEquals(1, mapIdJournal().size)
            assertEquals(1, mapIdLogs().size)
            g.finish(gHost)
        }

        // Invalid android.mapType still records the requested android.mapId so subsequent transitions diagnose accurately.
        Engine.journal.clear()
        ShadowLog.clear()
        fun mapTypeLogs() = ShadowLog.getLogsForTag("exact").map { it.msg }.filter { "android.mapType" in it }
        fun mapTypeJournal() = Engine.journal.filter { "android.mapType" in it }
        val h = Fixture()
        val hHost = h.host()
        h.show(hHost, zoom = 15, extra = base + mapOf("android.mapId" to "A"))
        val hSdk = h.current!!.sdk
        h.show(hHost, zoom = 15, extra = base + mapOf("android.mapId" to "B", "android.mapType" to "terrain"))
        assertEquals(1, mapIdJournal().size)
        assertEquals(1, mapIdLogs().size)
        assertEquals(GoogleMap.MAP_TYPE_TERRAIN, hSdk.currentMapType)
        h.show(hHost, zoom = 16, extra = base + mapOf("android.mapId" to "A", "android.mapType" to "roadmap"))
        assertEquals(1, mapIdJournal().size)
        assertEquals(1, mapTypeJournal().size)
        assertEquals(1, mapTypeLogs().size)
        assertEquals(GoogleMap.MAP_TYPE_TERRAIN, hSdk.currentMapType)
        assertEquals(15f, hSdk.camera.zoom)
        h.show(hHost, zoom = 15, extra = base + mapOf("android.mapId" to "B", "android.mapType" to "terrain"))
        assertEquals(2, mapIdJournal().size)
        assertEquals(2, mapIdLogs().size)
        // Changing mapId alongside an invalid mapType refuses both once, stays quiet on repeat, and keeps map state.
        h.show(hHost, zoom = 17, extra = base + mapOf("android.mapId" to "C", "android.mapType" to "roadmap"))
        assertEquals(3, mapIdJournal().size)
        assertEquals(3, mapIdLogs().size)
        assertEquals(2, mapTypeJournal().size)
        assertEquals(2, mapTypeLogs().size)
        assertEquals(GoogleMap.MAP_TYPE_TERRAIN, hSdk.currentMapType)
        assertEquals(15f, hSdk.camera.zoom)
        h.show(hHost, zoom = 18, extra = base + mapOf("android.mapId" to "C", "android.mapType" to "roadmap"))
        assertEquals(3, mapIdJournal().size)
        assertEquals(2, mapTypeJournal().size)
        h.show(hHost, zoom = 15, extra = base + mapOf("android.mapId" to "C", "android.mapType" to "satellite"))
        assertEquals(3, mapIdJournal().size)
        assertEquals(GoogleMap.MAP_TYPE_SATELLITE, hSdk.currentMapType)
        h.finish(hHost)
    }

    @Test fun placeholderWithoutApiKeyValidatesStyleUpdatesAndDeduplicates() {
        fun mapTypeLogs() = ShadowLog.getLogsForTag("exact").map { it.msg }.filter { "android.mapType" in it }
        fun mapTypeJournal() = Engine.journal.filter { "android.mapType" in it }
        fun mapIdLogs() = ShadowLog.getLogsForTag("exact").map { it.msg }.filter { "android.mapId" in it }
        fun mapIdJournal() = Engine.journal.filter { "android.mapId" in it }

        // Mounting valid on a no-key development build, then updating to invalid android.mapType refuses and deduplicates.
        val f = Fixture(hasApiKey = false)
        val host = f.host()
        f.show(host, zoom = 15, extra = mapOf("android.mapType" to "normal", "android.mapId" to "A"))
        val placeholder = host.taker(7, 2, 3, 0L)!!
        assertTrue(placeholder is android.widget.TextView)
        assertEquals(0, mapTypeJournal().size)
        assertEquals(0, mapTypeLogs().size)
        assertEquals(0, mapIdJournal().size)

        f.show(host, zoom = 15, extra = mapOf("android.mapType" to "roadmap", "android.mapId" to "A"))
        assertEquals(1, mapTypeJournal().size)
        assertEquals(1, mapTypeLogs().size)
        f.show(host, zoom = 16, extra = mapOf("android.mapType" to "roadmap", "android.mapId" to "A"))
        assertEquals(1, mapTypeJournal().size)
        assertEquals(1, mapTypeLogs().size)
        f.show(host, zoom = 16, extra = mapOf("android.mapType" to "", "android.mapId" to "A"))
        assertEquals(2, mapTypeJournal().size)
        assertEquals(2, mapTypeLogs().size)
        f.show(host, zoom = 16, extra = mapOf("android.mapType" to "terrain", "android.mapId" to "B"))
        assertEquals(1, mapIdJournal().size)
        assertEquals(1, mapIdLogs().size)
        f.show(host, zoom = 17, extra = mapOf("android.mapType" to "terrain", "android.mapId" to "B"))
        assertEquals(1, mapIdJournal().size)
        f.show(host, zoom = 17, extra = mapOf("android.mapType" to "roadmap", "android.mapId" to "A"))
        assertEquals(1, mapIdJournal().size)
        assertEquals(3, mapTypeJournal().size)
        assertEquals(3, mapTypeLogs().size)
        f.show(host, zoom = 17, extra = mapOf("android.mapType" to "terrain", "android.mapId" to "B"))
        assertEquals(2, mapIdJournal().size)
        assertEquals(2, mapIdLogs().size)
        f.finish(host)
        f.module.update(placeholder, JSONObject().put("android.mapType", "bogus"))
        assertEquals(3, mapTypeJournal().size)

        // Mounting directly with an invalid android.mapType through Natives.ensure refuses once (not twice) and re-arms after valid.
        Engine.journal.clear()
        ShadowLog.clear()
        val g = Fixture(hasApiKey = false)
        val gHost = g.host()
        g.show(gHost, zoom = 15, extra = mapOf("android.mapType" to "roadmap"))
        assertEquals(1, mapTypeJournal().size)
        assertEquals(1, mapTypeLogs().size)
        g.show(gHost, zoom = 16)
        g.show(gHost, zoom = 16, extra = mapOf("android.mapType" to "roadmap"))
        assertEquals(2, mapTypeJournal().size)
        assertEquals(2, mapTypeLogs().size)
        g.finish(gHost)
    }

    @Test fun androidMapTypeAppliesBeforeHatchUpdatesRestoresOnClearAndRefusesUnknownWords() {
        val cases = listOf(
            "normal" to GoogleMap.MAP_TYPE_NORMAL,
            "satellite" to GoogleMap.MAP_TYPE_SATELLITE,
            "hybrid" to GoogleMap.MAP_TYPE_HYBRID,
            "terrain" to GoogleMap.MAP_TYPE_TERRAIN,
        )
        for ((word, expectedType) in cases) {
            var hatchObserved: Int? = null
            MapsModule.hatch = { m -> hatchObserved = m.mapType }
            val f = Fixture()
            val host = f.host()
            f.show(host, zoom = 15, extra = mapOf("android.mapType" to word))
            val sdk = f.current!!.sdk
            assertEquals("hatch saw $word", expectedType, hatchObserved)
            assertEquals(expectedType, sdk.currentMapType)
            assertEquals(1, sdk.mapTypeWrites)
            f.show(host, zoom = 15)
            assertEquals("clear $word restored normal", GoogleMap.MAP_TYPE_NORMAL, sdk.currentMapType)
            assertEquals(2, sdk.mapTypeWrites)
            f.finish(host)
        }

        // Unstyled map never writes mapType, preserves hatch's mapType, snapshots on first authored write, and restores on clear.
        var hatchCalls = 0
        MapsModule.hatch = { m ->
            hatchCalls++
            m.mapType = GoogleMap.MAP_TYPE_TERRAIN
        }
        val f = Fixture()
        val host = f.host()
        val markers = mapOf("markers" to """[{"id":"ferry","latitude":37.7955,"longitude":-122.3937,"title":"Ferry Building"}]""")
        f.show(host, zoom = 15, extra = markers + mapOf("aria-label" to "Store map"))
        val view = host.taker(7, 2, 3, 0L)!!
        val sdk = f.current!!.sdk
        assertEquals(1, hatchCalls)
        assertEquals(GoogleMap.MAP_TYPE_TERRAIN, sdk.currentMapType)
        assertEquals(1, sdk.mapTypeWrites)

        // Unstyled update leaves hatch's mapType untouched.
        f.show(host, zoom = 14, extra = markers + mapOf("aria-label" to "Updated map"))
        assertEquals(GoogleMap.MAP_TYPE_TERRAIN, sdk.currentMapType)
        assertEquals(1, sdk.mapTypeWrites)

        // Runtime transitions across types without moving camera or touching markers; redundant update skips write.
        val movesBefore = sdk.moves
        val markerBefore = sdk.markers.single()
        f.show(host, zoom = 14, extra = markers + mapOf("android.mapType" to "satellite"))
        assertEquals(GoogleMap.MAP_TYPE_SATELLITE, sdk.currentMapType)
        assertEquals(2, sdk.mapTypeWrites)
        f.show(host, zoom = 14, extra = markers + mapOf("android.mapType" to "satellite", "aria-label" to "Same style"))
        assertEquals(2, sdk.mapTypeWrites)
        f.show(host, zoom = 14, extra = markers + mapOf("android.mapType" to "hybrid"))
        assertEquals(GoogleMap.MAP_TYPE_HYBRID, sdk.currentMapType)
        assertEquals(3, sdk.mapTypeWrites)
        f.show(host, zoom = 14, extra = markers + mapOf("android.mapType" to "normal"))
        assertEquals(GoogleMap.MAP_TYPE_NORMAL, sdk.currentMapType)
        assertEquals(4, sdk.mapTypeWrites)
        assertEquals(movesBefore, sdk.moves)
        assertSame(markerBefore, sdk.markers.single())

        // Clearing restores hatch's snapshotted MAP_TYPE_TERRAIN.
        f.show(host, zoom = 14, extra = markers + mapOf("aria-label" to "Restored"))
        assertEquals(GoogleMap.MAP_TYPE_TERRAIN, sdk.currentMapType)
        assertEquals(5, sdk.mapTypeWrites)

        // Re-styling after clear snapshots the new current mapType and restores it on a second clear.
        f.current!!.map.mapType = GoogleMap.MAP_TYPE_SATELLITE
        f.show(host, zoom = 14, extra = markers + mapOf("android.mapType" to "hybrid"))
        assertEquals(GoogleMap.MAP_TYPE_HYBRID, sdk.currentMapType)
        f.show(host, zoom = 14, extra = markers)
        assertEquals(GoogleMap.MAP_TYPE_SATELLITE, sdk.currentMapType)

        // Unknown android.mapType values through Natives.ensure refuse by name without throwing and preserve last valid state.
        fun mapTypeLogs() = ShadowLog.getLogsForTag("exact").map { it.msg }.filter { "android.mapType" in it }
        fun mapTypeJournal() = Engine.journal.filter { "android.mapType" in it }
        Engine.journal.clear()
        ShadowLog.clear()
        f.show(host, zoom = 14, latitude = 1.0, longitude = 2.0, extra = markers + mapOf("android.mapType" to "terrain", "aria-label" to "Valid map"))
        assertEquals(GoogleMap.MAP_TYPE_TERRAIN, sdk.currentMapType)
        assertEquals("Valid map", view.contentDescription)
        val validCamera = sdk.camera
        var expectedRefusals = 0
        for (bad in listOf("roadmap", "", "mutedStandard")) {
            expectedRefusals++
            f.show(host, zoom = 18, latitude = 9.0, longitude = 9.0, extra = markers + mapOf("aria-label" to "Bad", "android.mapType" to bad))
            assertEquals("journal refusals for `$bad`", expectedRefusals, mapTypeJournal().size)
            assertEquals("log refusals for `$bad`", expectedRefusals, mapTypeLogs().size)
            assertEquals(GoogleMap.MAP_TYPE_TERRAIN, sdk.currentMapType)
            assertEquals(validCamera, sdk.camera)
            assertEquals("Valid map", view.contentDescription)
            assertSame(markerBefore, sdk.markers.single())
            // Repeated render with the same invalid word stays quiet and preserves state.
            f.show(host, zoom = 19, latitude = 8.0, longitude = 8.0, extra = markers + mapOf("aria-label" to "Still bad", "android.mapType" to bad))
            assertEquals(expectedRefusals, mapTypeJournal().size)
            assertEquals(expectedRefusals, mapTypeLogs().size)
            assertEquals(GoogleMap.MAP_TYPE_TERRAIN, sdk.currentMapType)
            assertEquals("Valid map", view.contentDescription)
        }
        // Returning to a valid prop clears the refusal state so a later invalid attempt is diagnosed again.
        f.show(host, zoom = 14, latitude = 1.0, longitude = 2.0, extra = markers + mapOf("android.mapType" to "terrain", "aria-label" to "Valid map"))
        f.show(host, zoom = 18, latitude = 9.0, longitude = 9.0, extra = markers + mapOf("aria-label" to "Bad again", "android.mapType" to "roadmap"))
        assertEquals(expectedRefusals + 1, mapTypeJournal().size)
        assertEquals(expectedRefusals + 1, mapTypeLogs().size)
        assertEquals(GoogleMap.MAP_TYPE_TERRAIN, sdk.currentMapType)
        assertEquals("Valid map", view.contentDescription)
        f.finish(host)

        // Unknown android.mapType before onMapReady refuses without throwing and preserves pending valid props.
        Engine.journal.clear()
        ShadowLog.clear()
        MapsModule.hatch = null
        val g = Fixture()
        val pendingProps = JSONObject().put("latitude", 1.0).put("longitude", 2.0).put("android.mapType", "terrain")
        val pendingView = g.module.view("exact-map", "1", "pending", g.activity, pendingProps) { _, _ -> }
        val badPending = JSONObject().put("latitude", 1.0).put("longitude", 2.0).put("android.mapType", "roadmap")
        g.module.update(pendingView, badPending)
        assertEquals(1, mapTypeJournal().size)
        assertEquals(1, mapTypeLogs().size)
        g.module.viewLifecycle(pendingView, ViewLifecycle.CREATE, null)
        val pendingSurface = Shadow.extract<MapSurface>(pendingView)
        assertEquals(GoogleMap.MAP_TYPE_TERRAIN, pendingSurface.sdk.currentMapType)
        g.module.destroyView(pendingView)
        g.controller.pause().stop().destroy()
    }

    @Test fun invalidInitialMapTypeDefersMapCreationLoadAndHatchUntilFirstValidRender() {
        fun mapTypeLogs() = ShadowLog.getLogsForTag("exact").map { it.msg }.filter { "android.mapType" in it }
        fun mapTypeJournal() = Engine.journal.filter { "android.mapType" in it }
        fun mapIdJournal() = Engine.journal.filter { "android.mapId" in it }
        val markers = mapOf("markers" to """[{"id":"ferry","latitude":37.7955,"longitude":-122.3937,"title":"Ferry Building"}]""")

        // Initial invalid android.mapType constructs no MapView and keeps load and hatch silent; first valid render invokes each once.
        for (bad in listOf("roadmap", "", "mutedStandard")) {
            Engine.journal.clear()
            ShadowLog.clear()
            MapSurface.constructions = 0
            var hatchCalls = 0
            var hatchObserved: Int? = null
            MapsModule.hatch = { m -> hatchCalls++; hatchObserved = m.mapType }
            val f = Fixture()
            val host = f.host()
            f.activity.setContentView(host)
            f.show(host, zoom = 15, latitude = 3.0, longitude = 4.0,
                extra = markers + mapOf("android.mapType" to bad, "android.mapId" to "8e0a97af9386fef", "aria-label" to "Bad create"))
            val view = host.taker(7, 2, 3, 0L)!!
            assertEquals("no MapView constructed for `$bad`", 0, MapSurface.constructions)
            assertNull(f.current)
            assertEquals("no load emitted for `$bad`", 0, f.loads())
            assertEquals("no hatch called for `$bad`", 0, hatchCalls)
            assertEquals("create journal refusal for `$bad`", 1, mapTypeJournal().size)
            assertEquals("create log refusal for `$bad`", 1, mapTypeLogs().size)
            assertEquals(0, mapIdJournal().size)
            assertNotEquals("Bad create", view.contentDescription)

            // Repeated render with the same invalid value stays quiet and keeps map creation deferred.
            f.show(host, zoom = 16, latitude = 5.0, longitude = 6.0,
                extra = markers + mapOf("android.mapType" to bad, "android.mapId" to "8e0a97af9386fef", "aria-label" to "Still bad"))
            assertEquals(0, MapSurface.constructions)
            assertEquals(0, f.loads())
            assertEquals(0, hatchCalls)
            assertEquals(1, mapTypeJournal().size)

            // First valid render constructs MapView once, applies style/camera/markers before hatch, and emits load once.
            f.show(host, zoom = 15, latitude = 3.0, longitude = 4.0,
                extra = markers + mapOf("android.mapType" to "satellite", "android.mapId" to "8e0a97af9386fef", "aria-label" to "Recovered"))
            val surface = f.current!!
            val sdk = surface.sdk
            assertEquals(1, MapSurface.constructions)
            assertEquals(1, f.loads())
            assertEquals(1, hatchCalls)
            assertEquals(GoogleMap.MAP_TYPE_SATELLITE, hatchObserved)
            assertEquals("8e0a97af9386fef", surface.options?.mapId)
            assertEquals(GoogleMap.MAP_TYPE_SATELLITE, sdk.currentMapType)
            assertEquals(LatLng(3.0, 4.0), sdk.camera.target)
            assertEquals(15f, sdk.camera.zoom)
            assertEquals("ferry", sdk.markers.single().tag)
            val child = (view as android.view.ViewGroup).getChildAt(0)
            val containerInfo = view.createAccessibilityNodeInfo()
            assertFalse(containerInfo.isClickable)
            assertNull(containerInfo.contentDescription)
            assertFalse(view.isImportantForAccessibility)
            val childInfo = child.createAccessibilityNodeInfo()
            assertTrue(child.isImportantForAccessibility)
            assertTrue(childInfo.isClickable)
            assertEquals("Recovered", childInfo.contentDescription?.toString())
            assertEquals(200, child.width)
            assertEquals(300, child.height)
            assertEquals(1, surface.created)
            assertEquals(1, surface.started)
            assertEquals(1, surface.resumed)
            assertEquals(0, mapIdJournal().size)

            // Touch panning still reserves interception through the recovered view.
            val down = android.view.MotionEvent.obtain(100, 100, 0, 50f, 50f, 0)
            view.dispatchTouchEvent(down)
            down.recycle()
            assertTrue(host.keeps)

            // Subsequent valid render updates without re-emitting load or re-invoking hatch, and clear restores normal.
            f.show(host, zoom = 15, latitude = 3.0, longitude = 4.0,
                extra = markers + mapOf("android.mapId" to "8e0a97af9386fef", "aria-label" to "Store map"))
            assertEquals(1, MapSurface.constructions)
            assertEquals(1, f.loads())
            assertEquals(1, hatchCalls)
            assertEquals(GoogleMap.MAP_TYPE_NORMAL, sdk.currentMapType)
            assertNull(view.createAccessibilityNodeInfo().contentDescription)
            assertTrue(child.createAccessibilityNodeInfo().isClickable)
            assertEquals("Store map", child.createAccessibilityNodeInfo().contentDescription?.toString())

            // Post-recovery invalid android.mapType and android.mapId changes diagnose normally.
            f.show(host, zoom = 15, latitude = 3.0, longitude = 4.0,
                extra = markers + mapOf("android.mapType" to "roadmap", "android.mapId" to "other-id"))
            assertEquals(2, mapTypeJournal().size)
            assertEquals(1, mapIdJournal().size)
            assertEquals(1, f.loads())
            assertEquals(1, hatchCalls)
            f.finish(host)
            assertEquals(1, surface.paused)
            assertEquals(1, surface.stopped)
            assertEquals(1, surface.destroyed)
        }

        // First valid render after refusal may omit android.mapType (unstyled) and supply a different android.mapId.
        Engine.journal.clear()
        ShadowLog.clear()
        MapSurface.constructions = 0
        var unstyledHatchCalls = 0
        MapsModule.hatch = { m -> unstyledHatchCalls++; m.mapType = GoogleMap.MAP_TYPE_TERRAIN }
        val u = Fixture()
        val uHost = u.host()
        u.show(uHost, zoom = 15, extra = mapOf("android.mapType" to "roadmap", "android.mapId" to "A"))
        assertEquals(0, MapSurface.constructions)
        assertEquals(0, u.loads())
        assertEquals(0, unstyledHatchCalls)
        u.show(uHost, zoom = 15, extra = mapOf("android.mapId" to "B"))
        assertEquals(1, MapSurface.constructions)
        assertEquals("B", u.current!!.options?.mapId)
        assertEquals(0, mapIdJournal().size)
        assertEquals(1, u.loads())
        assertEquals(1, unstyledHatchCalls)
        assertEquals(GoogleMap.MAP_TYPE_TERRAIN, u.current!!.sdk.currentMapType)
        assertEquals(1, u.current!!.sdk.mapTypeWrites)
        u.show(uHost, zoom = 15, extra = mapOf("android.mapType" to "satellite", "android.mapId" to "B"))
        assertEquals(GoogleMap.MAP_TYPE_SATELLITE, u.current!!.sdk.currentMapType)
        u.show(uHost, zoom = 15, extra = mapOf("android.mapId" to "B"))
        assertEquals(GoogleMap.MAP_TYPE_TERRAIN, u.current!!.sdk.currentMapType)
        assertEquals(1, u.loads())
        assertEquals(1, unstyledHatchCalls)
        u.show(uHost, zoom = 15, extra = mapOf("android.mapId" to "C"))
        assertEquals(1, mapIdJournal().size)
        u.finish(uHost)

        // Destroying before any valid render constructs no MapView and ignores late updates.
        Engine.journal.clear()
        ShadowLog.clear()
        MapSurface.constructions = 0
        var destroyedHatchCalls = 0
        MapsModule.hatch = { destroyedHatchCalls++ }
        val d = Fixture()
        val dHost = d.host()
        d.show(dHost, zoom = 15, extra = mapOf("android.mapType" to "roadmap"))
        val dView = dHost.taker(7, 2, 3, 0L)!!
        d.finish(dHost)
        d.module.update(dView, JSONObject().put("latitude", 1.0).put("longitude", 2.0).put("android.mapType", "terrain"))
        assertEquals(0, MapSurface.constructions)
        assertEquals(0, d.loads())
        assertEquals(0, destroyedHatchCalls)

        // Direct lifecycle: valid update before CREATE constructs MapView without emitting load/hatch until CREATE.
        Engine.journal.clear()
        ShadowLog.clear()
        MapSurface.constructions = 0
        var directHatchCalls = 0
        var directHatchObserved: Int? = null
        MapsModule.hatch = { m -> directHatchCalls++; directHatchObserved = m.mapType }
        val direct = Fixture()
        val directEvents = mutableListOf<String>()
        val directView = direct.module.view("exact-map", "1", "direct", direct.activity,
            JSONObject().put("latitude", 1.0).put("longitude", 2.0).put("android.mapType", "roadmap")) { k, _ -> directEvents.add(k) }
        assertEquals(0, MapSurface.constructions)
        assertEquals(0, directEvents.size)
        assertEquals(0, directHatchCalls)
        direct.module.update(directView, JSONObject().put("latitude", 1.0).put("longitude", 2.0).put("android.mapType", "terrain"))
        assertEquals(1, MapSurface.constructions)
        assertEquals(0, directEvents.size)
        assertEquals(0, directHatchCalls)
        direct.module.viewLifecycle(directView, ViewLifecycle.CREATE, null)
        assertEquals(listOf("load"), directEvents)
        assertEquals(1, directHatchCalls)
        assertEquals(GoogleMap.MAP_TYPE_TERRAIN, directHatchObserved)
        direct.module.destroyView(directView)
        direct.controller.pause().stop().destroy()

        // Pending view preserves saved state across activity recreation and replays only the current lifecycle phase.
        Engine.journal.clear()
        ShadowLog.clear()
        MapsModule.hatch = { m -> m.mapType = GoogleMap.MAP_TYPE_TERRAIN }
        val origin = Fixture()
        val originHost = origin.host()
        origin.show(originHost, zoom = 15)
        MapsModule.hatch = null
        origin.show(originHost, zoom = 15, extra = mapOf("android.mapType" to "satellite"))
        val panned = CameraPosition(LatLng(40.0, 50.0), 17f, 0f, 0f)
        origin.current!!.sdk.camera = panned
        val saved = originHost.lifecycle.save()
        origin.finish(originHost)

        MapSurface.constructions = 0
        var recreatedHatchCalls = 0
        MapsModule.hatch = { recreatedHatchCalls++ }
        val rec = Fixture()
        val recHost = rec.host(saved)
        rec.show(recHost, zoom = 15, extra = mapOf("android.mapType" to "roadmap"))
        assertEquals(0, MapSurface.constructions)
        assertEquals(0, rec.loads())
        assertEquals(0, recreatedHatchCalls)
        val resaved = recHost.lifecycle.save()
        recHost.lifecycle.event(ViewLifecycle.PAUSE)
        recHost.lifecycle.event(ViewLifecycle.STOP)
        rec.show(recHost, zoom = 15)
        assertEquals(1, MapSurface.constructions)
        assertEquals(1, rec.current!!.created)
        assertEquals(0, rec.current!!.started)
        assertEquals(0, rec.current!!.resumed)
        assertEquals(1, rec.loads())
        assertEquals(1, recreatedHatchCalls)
        assertEquals(panned, rec.current!!.sdk.camera)
        assertEquals(0, rec.current!!.sdk.moves)
        assertEquals(GoogleMap.MAP_TYPE_TERRAIN, rec.current!!.sdk.currentMapType)
        rec.finish(recHost)

        // State re-saved while pending still restores camera and savedMapType on a subsequent recreation.
        MapsModule.hatch = null
        val rec2 = Fixture()
        val rec2Host = rec2.host(resaved)
        rec2.show(rec2Host, zoom = 15)
        assertEquals(panned, rec2.current!!.sdk.camera)
        assertEquals(GoogleMap.MAP_TYPE_TERRAIN, rec2.current!!.sdk.currentMapType)
        rec2.finish(rec2Host)
    }

    @Test fun activityRecreationPreservesSnapshottedMapTypeAcrossClear() {
        // Hatch sets terrain while unstyled -> app applies satellite -> recreate activity -> clear prop restores terrain.
        MapsModule.hatch = { m -> m.mapType = GoogleMap.MAP_TYPE_TERRAIN }
        val f = Fixture()
        val host = f.host()
        f.show(host, zoom = 15)
        assertEquals(GoogleMap.MAP_TYPE_TERRAIN, f.current!!.sdk.currentMapType)
        MapsModule.hatch = null
        f.show(host, zoom = 15, extra = mapOf("android.mapType" to "satellite"))
        assertEquals(GoogleMap.MAP_TYPE_SATELLITE, f.current!!.sdk.currentMapType)
        val state = host.lifecycle.save()
        f.finish(host)

        val next = Fixture()
        var hatchObserved: Int? = null
        MapsModule.hatch = { m -> hatchObserved = m.mapType }
        val restored = next.host(state)
        next.show(restored, zoom = 15, extra = mapOf("android.mapType" to "satellite"))
        assertEquals(GoogleMap.MAP_TYPE_SATELLITE, next.current!!.sdk.currentMapType)
        assertEquals(GoogleMap.MAP_TYPE_SATELLITE, hatchObserved)
        next.show(restored, zoom = 15)
        assertEquals("clear after recreation restored hatch's terrain", GoogleMap.MAP_TYPE_TERRAIN, next.current!!.sdk.currentMapType)
        next.finish(restored)

        // Recreating directly into an unstyled render also restores the snapshotted terrain type.
        MapsModule.hatch = null
        val cleared = Fixture()
        val clearedHost = cleared.host(state)
        cleared.show(clearedHost, zoom = 15)
        assertEquals(GoogleMap.MAP_TYPE_TERRAIN, cleared.current!!.sdk.currentMapType)
        cleared.finish(clearedHost)

        // Recreating an unstyled map never writes mapType.
        val unstyled = Fixture()
        val unstyledHost = unstyled.host()
        unstyled.show(unstyledHost, zoom = 15)
        val unstyledState = unstyledHost.lifecycle.save()
        unstyled.finish(unstyledHost)
        val unstyledNext = Fixture()
        val unstyledRestored = unstyledNext.host(unstyledState)
        unstyledNext.show(unstyledRestored, zoom = 15)
        assertEquals(0, unstyledNext.current!!.sdk.mapTypeWrites)
        unstyledNext.finish(unstyledRestored)
    }

    @Test fun agentPlainTilesWinOverAndroidMapTypeWhileKeepingValidationAndMapId() {
        Engine.agent = true
        var hatchObserved: Int? = null
        MapsModule.hatch = { m -> hatchObserved = m.mapType }
        val f = Fixture()
        val host = f.host()
        f.show(host, zoom = 15, extra = mapOf("android.mapType" to "satellite", "android.mapId" to "8e0a97af9386fef"))
        val sdk = f.current!!.sdk
        assertTrue(f.current!!.constructedWithOptions)
        assertEquals("8e0a97af9386fef", f.current!!.options?.mapId)
        assertEquals(GoogleMap.MAP_TYPE_NONE, sdk.currentMapType)
        assertEquals(GoogleMap.MAP_TYPE_NONE, hatchObserved)
        assertEquals(1, sdk.mapTypeWrites)
        assertEquals(1, sdk.tileOverlays.size)

        // Runtime mapType updates and clearing never overwrite MAP_TYPE_NONE under the agent.
        f.show(host, zoom = 15, extra = mapOf("android.mapType" to "hybrid", "android.mapId" to "8e0a97af9386fef"))
        f.show(host, zoom = 15, extra = mapOf("android.mapType" to "terrain", "android.mapId" to "8e0a97af9386fef"))
        f.show(host, zoom = 15, extra = mapOf("android.mapId" to "8e0a97af9386fef"))
        assertEquals(GoogleMap.MAP_TYPE_NONE, sdk.currentMapType)
        assertEquals(1, sdk.mapTypeWrites)

        // Validation and mapId change refusal still apply through Natives.ensure under the agent.
        f.show(host, zoom = 15, extra = mapOf("android.mapType" to "roadmap", "android.mapId" to "8e0a97af9386fef"))
        assertEquals(1, Engine.journal.count { "android.mapType" in it })
        f.show(host, zoom = 15, extra = mapOf("android.mapId" to "other-id"))
        assertEquals(1, Engine.journal.count { "android.mapId" in it })
        assertEquals(GoogleMap.MAP_TYPE_NONE, sdk.currentMapType)
        f.finish(host)
    }

    @Test fun tappingMarkerWithoutSelectedPropSurvivesUnrelatedAndMarkerUpdates() {
        val f = Fixture()
        val host = f.host()
        val twoMarkers = org.json.JSONArray()
            .put(JSONObject().put("id", "ferry").put("latitude", 1.0).put("longitude", 2.0).put("title", "Ferry").put("zIndex", 10))
            .put(JSONObject().put("id", "coit").put("latitude", 1.1).put("longitude", 2.1).put("title", "Coit").put("zIndex", 20))
            .toString()
        f.show(host, zoom = 15, extra = mapOf("markers" to twoMarkers))
        val sdk = f.current!!.sdk
        fun shadowOf(id: String) = Shadow.extract<MarkerShadow>(
            sdk.markers.last { !Shadow.extract<MarkerShadow>(it).removed && Shadow.extract<MarkerShadow>(it).tagVal == id }
        )
        val ferryMarker = sdk.markers.single { Shadow.extract<MarkerShadow>(it).tagVal == "ferry" }
        val unselectedFerryZ = shadowOf("ferry").zIndexVal
        val unselectedCoitZ = shadowOf("coit").zIndexVal
        assertTrue(unselectedCoitZ > unselectedFerryZ)

        // Tap ferry with `selected` omitted: ferry elevates to selected zIndex and emits `change`.
        sdk.markerClickListener!!.onMarkerClick(ferryMarker)
        assertEquals(listOf("ferry"), f.events.filter { it.first == "change" }.map { it.second })
        assertTrue("tapped ferry should have selected zIndex", shadowOf("ferry").zIndexVal > unselectedCoitZ)

        // Unrelated prop update (`android.mapType`) with `selected` omitted keeps user selection.
        f.show(host, zoom = 15, extra = mapOf("markers" to twoMarkers, "android.mapType" to "terrain"))
        assertTrue("unrelated update cleared tapped ferry selection", shadowOf("ferry").zIndexVal > unselectedCoitZ)
        assertEquals(1, f.events.count { it.first == "change" })

        // Updating markers while keeping ferry and omitting `selected` keeps user selection.
        val updatedMarkers = org.json.JSONArray()
            .put(JSONObject().put("id", "ferry").put("latitude", 1.0).put("longitude", 2.0).put("title", "Ferry").put("zIndex", 10))
            .put(JSONObject().put("id", "coit").put("latitude", 1.1).put("longitude", 2.1).put("title", "Coit Tower").put("zIndex", 20))
            .toString()
        f.show(host, zoom = 15, extra = mapOf("markers" to updatedMarkers, "android.mapType" to "terrain"))
        assertTrue("marker update keeping ferry cleared tapped selection", shadowOf("ferry").zIndexVal > unselectedCoitZ)

        // Authoring `selected=coit` selects coit and deselects ferry; omitting authored `selected` clears it.
        f.show(host, zoom = 15, extra = mapOf("markers" to updatedMarkers, "selected" to "coit"))
        assertEquals(unselectedFerryZ, shadowOf("ferry").zIndexVal, 0f)
        assertTrue("authored selected=coit should elevate coit", shadowOf("coit").zIndexVal > unselectedCoitZ)
        f.show(host, zoom = 15, extra = mapOf("markers" to updatedMarkers))
        assertEquals(unselectedFerryZ, shadowOf("ferry").zIndexVal, 0f)
        assertEquals(unselectedCoitZ, shadowOf("coit").zIndexVal, 0f)

        // Removing a tapped marker when `selected` is omitted clears selection so re-adding it starts unselected.
        val liveFerry = sdk.markers.last { !Shadow.extract<MarkerShadow>(it).removed && Shadow.extract<MarkerShadow>(it).tagVal == "ferry" }
        sdk.markerClickListener!!.onMarkerClick(liveFerry)
        assertTrue(shadowOf("ferry").zIndexVal > unselectedCoitZ)
        val onlyCoit = org.json.JSONArray()
            .put(JSONObject().put("id", "coit").put("latitude", 1.1).put("longitude", 2.1).put("title", "Coit Tower").put("zIndex", 20))
            .toString()
        f.show(host, zoom = 15, extra = mapOf("markers" to onlyCoit))
        f.show(host, zoom = 15, extra = mapOf("markers" to updatedMarkers))
        assertEquals(unselectedFerryZ, shadowOf("ferry").zIndexVal, 0f)
        f.finish(host)
    }
}
