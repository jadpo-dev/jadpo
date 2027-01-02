package dev.jadpo.app

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import java.net.URI

/**
 * Whether the app has the page at `address`. Each of `links` is a page's
 * address, `{}` in it for what may be anything, after `+` for one the app has
 * and `-` for one only the web does. The first that fits decides.
 */
fun hasPage(links: String, address: String): Boolean {
    val parts = address.substringBefore('#').substringBefore('?').split('/')
    val fits = links.split(' ').filter { it.length > 1 }.firstOrNull { link ->
        val own = link.drop(1).split('/')
        own.size == parts.size && own.zip(parts).all { (part, given) -> if (part == "{}") given.isNotEmpty() else part == given }
    }
    return fits?.startsWith('+') == true
}

/** Where on `site` the address `whole` is, or `null` when it is somewhere else. */
fun onSite(site: String, whole: String): String? {
    val own = runCatching { URI(site) }.getOrNull() ?: return null
    val to = runCatching { URI(whole) }.getOrNull() ?: return null
    val same = own.scheme.equals(to.scheme, true) && own.rawAuthority.equals(to.rawAuthority, true)
    if (!same) return null
    val path = to.rawPath.orEmpty().ifEmpty { "/" }
    return (path + to.rawQuery?.let { "?$it" }.orEmpty()).takeIf(::isHere)
}

/**
 * Opens `to` in whatever the phone has for it. What is on the app's own site
 * goes to the phone's browser by name, since this app may be what the phone
 * has for it.
 */
fun Context.openOutside(to: String) {
    val asked = Intent(Intent.ACTION_VIEW, Uri.parse(to))
    if (to.startsWith("http")) {
        // A browser then opens over the app, with a cross that leads back to it.
        asked.putExtras(Bundle().apply { putBinder("android.support.customtabs.extra.SESSION", null) })
    }
    if (onSite(BuildConfig.SITE, to) != null) {
        asked.setPackage(browser() ?: return)
    }
    if (this !is Activity || this is LinkActivity) asked.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    try {
        startActivity(asked)
    } catch (_: ActivityNotFoundException) {
        // There is nothing on the phone to open it with.
    }
}

/** The phone's browser: the one someone has chosen, or else the first there is. */
private fun Context.browser(): String? {
    val any = Intent(Intent.ACTION_VIEW, Uri.fromParts("https", "", null)).addCategory(Intent.CATEGORY_BROWSABLE)
    val all = packageManager.queryIntentActivities(any, 0).map { it.activityInfo.packageName }.filter { it != packageName }
    val chosen = packageManager.resolveActivity(any, 0)?.activityInfo?.packageName
    return all.firstOrNull { it == chosen } ?: all.firstOrNull()
}

/**
 * What a link to the site opens, wherever it was pressed. It shows nothing
 * itself: the page opens in the app as it already is, over a browser the app
 * had opened, or in the browser when it isn't one of the app's. A provider's
 * page leads back here too, once it has signed someone in.
 */
class LinkActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val whole = intent?.dataString
        val said = intent?.data?.takeIf { it.scheme == packageName && it.host == "signed-in" }?.encodedQuery
        val to = whole?.let { onSite(BuildConfig.SITE, it) }
        if (to != null && hasPage(BuildConfig.LINKS, to)) {
            app(MainActivity.LINK, to)
        } else if (said != null) {
            app(MainActivity.SAID, said)
        } else if (to != null) {
            openOutside(whole)
        }
        finish()
    }

    private fun app(name: String, value: String) = startActivity(
        Intent(this, MainActivity::class.java)
            .putExtra(name, value)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP),
    )
}
