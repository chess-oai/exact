package dev.exact.canvas

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Bundle

/** The Custom Tabs intent protocol, also used by @exact/in-app-browser's AndroidX builder.
 * A null SESSION binder requests a tab without binding a service.
 * https://developer.android.com/reference/androidx/browser/customtabs/CustomTabsIntent#EXTRA_SESSION */
object SystemBrowser {
    const val SERVICE = "android.support.customtabs.action.CustomTabsService"
    const val SESSION = "android.support.customtabs.extra.SESSION"

    /** [intent] may carry a package's AndroidX options. Auth selects only browsers so a claimed
     * authorization link cannot open another app; ordinary content keeps Android's link resolution. */
    fun launch(activity: Activity, uri: Uri, intent: Intent = Intent(Intent.ACTION_VIEW), browserOnly: Boolean = false,
               customTabs: Boolean = true, options: Bundle? = null,
               start: ((Intent, Bundle?) -> Unit)? = null) {
        fun open(target: Intent) { if (start != null) start(target, options) else activity.startActivity(target, options) }
        intent.data = uri
        if (!browserOnly) {
            if (customTabs) {
                if (!intent.hasExtra(SESSION)) intent.putExtras(Bundle().apply { putBinder(SESSION, null) })
            } else intent.removeExtra(SESSION)
            open(intent)
            return
        }
        val manager = activity.packageManager
        val browsers = browsers(manager).toMutableList()
        fun target(pkg: String) = Intent(intent).setPackage(pkg).apply {
            if (customTabs && offersTabs(manager, pkg)) {
                if (!hasExtra(SESSION)) putExtras(Bundle().apply { putBinder(SESSION, null) })
            } else removeExtra(SESSION)
        }
        val default = defaultBrowser(manager)
        if (default in browsers) {
            try {
                open(target(default!!))
                return
            } catch (_: ActivityNotFoundException) {
                // A browser can disappear between resolution and launch. Keep the remaining choices.
                browsers.remove(default)
            }
        }
        val choices = browsers.map(::target)
        if (choices.isEmpty()) throw ActivityNotFoundException("no system browser")
        val launch = if (choices.size == 1) choices.first() else {
            Intent.createChooser(choices.first(), null)
                .putExtra(Intent.EXTRA_INITIAL_INTENTS, choices.drop(1).toTypedArray())
        }
        open(launch)
    }

    /** The browser a `browserOnly` [launch] opens unless it vanishes first: the default when it qualifies, else the
     * sole qualifying browser; null when the person chooses or none qualifies. */
    fun first(activity: Activity): String? {
        val manager = activity.packageManager
        val browsers = browsers(manager)
        return defaultBrowser(manager)?.takeIf { it in browsers } ?: browsers.singleOrNull()
    }

    /** Whether [pkg] has a Custom Tabs service. */
    fun offersTabs(manager: PackageManager, pkg: String) = manager.resolveService(Intent(SERVICE).setPackage(pkg), 0) != null

    private fun defaultBrowser(manager: PackageManager) = manager.resolveActivity(
        Intent(Intent.ACTION_VIEW, Uri.parse("https://")), PackageManager.MATCH_DEFAULT_ONLY,
    )?.activityInfo?.packageName

    /** The packages that handle every http and https link. An app claiming the authorization host must not receive a
     * browser session. */
    private fun browsers(manager: PackageManager): Set<String> {
        fun handlers(scheme: String) = manager.queryIntentActivities(
            Intent(Intent.ACTION_VIEW, Uri.parse("$scheme://")),
            PackageManager.MATCH_DEFAULT_ONLY or PackageManager.GET_RESOLVED_FILTER,
        ).filter { info ->
            val filter = info.filter
            filter != null && filter.hasCategory(Intent.CATEGORY_BROWSABLE) &&
                filter.hasDataScheme(scheme) && filter.countDataAuthorities() == 0
        }.map { it.activityInfo.packageName }.toSet()
        return handlers("https").intersect(handlers("http"))
    }
}
