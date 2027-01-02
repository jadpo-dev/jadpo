package dev.jadpo.app

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import org.json.JSONObject

/** What outlives the screen being turned. */
class Held(app: android.app.Application) : AndroidViewModel(app) {
    private val shared = Shared.of(app)
    val pictures = Pictures(shared.site)
    val pages = Pages(shared.site, shared.keeps, BuildConfig.START, viewModelScope, Dispatchers.IO, shared.waiting)

    override fun onCleared() {
        // What is sent from now on is told when the app is next open.
        shared.waiting.heard = null
    }
}

class MainActivity : ComponentActivity() {
    private val held by viewModels<Held>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        savedInstanceState?.getString(OPEN)?.let(held.pages::again)
        // One the phone opens again is as it was left, whatever first opened it.
        if (savedInstanceState == null) follow(intent)
        held.pages.begin()
        setContent { Whole(held.pages, held.pictures, ::openOutside) }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        follow(intent)
    }

    private fun follow(intent: Intent?) {
        intent?.getStringExtra(LINK)?.takeIf(::isHere)?.let(held.pages::arrive)
        intent?.getStringExtra(SAID)?.let(held.pages::signedIn)
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        // A phone keeps only so much, and someone's place is worth more than what they typed.
        held.pages.kept().takeIf { it.length < 100_000 }?.let { outState.putString(OPEN, it) }
    }

    companion object {
        /** The address on the site that a link opened the app at. */
        const val LINK = "link"

        /** What a provider said of a sign-in, as its page led back with it. */
        const val SAID = "said"
        private const val OPEN = "open"
    }
}

/** How often a page whose record may change is read again while it is looked at. */
private const val AGAIN = 10_000L

@Composable
private fun Whole(pages: Pages, pictures: Pictures, leave: (String) -> Unit) {
    val entry = pages.top
    val page = entry?.page ?: pages.open.lastOrNull { it.page != null }?.page
    val owner = LocalLifecycleOwner.current
    LaunchedEffect(owner) {
        var before = false
        owner.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            // Something may have happened since, such as paying on another site.
            if (before) pages.top?.let { pages.read(it, quiet = true) }
            pages.flush()
            before = true
            while (true) {
                delay(AGAIN)
                pages.flush()
                pages.top?.let { if (it.page?.has("live") == true && !it.loading) pages.read(it, quiet = true) }
            }
        }
    }
    LaunchedEffect(pages.leaves) {
        pages.leaves?.let {
            pages.leaves = null
            leave(it)
        }
    }
    val activity = LocalActivity.current
    LaunchedEffect(pages.asksPasskey) {
        pages.asksPasskey?.let { asks ->
            if (activity != null) askForPasskey(activity, asks, pages::withPasskey)
            pages.asksPasskey = null
        }
    }
    Look(page?.text("language"), page?.yes("right_to_left")) {
        CompositionLocalProvider(LocalPictures provides pictures) {
            BackHandler(pages.open.size > 1) { pages.back() }
            val bar = remember { SnackbarHostState() }
            LaunchedEffect(pages.done) {
                pages.done?.let {
                    bar.showSnackbar(it)
                    pages.done = null
                }
            }
            val missed = words(R.string.app_not_sent)
            LaunchedEffect(pages.waiting.missed) {
                if (pages.waiting.missed) {
                    pages.waiting.told()
                    pages.done = missed
                }
            }
            val site = page?.held("site")
            var menu by remember { mutableStateOf(false) }
            Scaffold(
                topBar = { Top(pages, site) { menu = true } },
                snackbarHost = { SnackbarHost(bar) },
                containerColor = shades.page,
                contentColor = shades.text,
            ) { inside -> if (entry != null) Shown(pages, entry, inside) }
            if (menu && site != null) Menu(pages, entry, site) { menu = false }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Top(pages: Pages, site: JSONObject?, menu: () -> Unit) {
    val name = site?.text("name") ?: words(R.string.app_name)
    Column {
        TopAppBar(
            title = {
                Text(
                    name,
                    Modifier.clickable(role = Role.Button) { pages.home() },
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.titleMedium,
                )
            },
            navigationIcon = {
                if (pages.open.size > 1) {
                    IconButton(pages::back) { Icon(painterResource(R.drawable.back), words(R.string.app_back)) }
                }
            },
            actions = {
                // What counts something, such as a basket, is wanted from everywhere.
                for (link in site?.all("header").orEmpty().filter { it.yes("counts") && it.has("to") }) {
                    TextButton({ link.text("to")?.let(pages::open) }) {
                        Text(link.text("words") ?: "", color = shades.text)
                    }
                }
                if (site != null) {
                    IconButton(menu) { Icon(painterResource(R.drawable.menu), words(R.string.app_menu)) }
                }
            },
            colors = TopAppBarDefaults.topAppBarColors(shades.page, shades.page),
        )
        HorizontalDivider(color = shades.line)
    }
}

/** What is in the menu: everywhere the app has links to, its search and its languages. */
@Composable
private fun Menu(pages: Pages, entry: Entry?, site: JSONObject, shut: () -> Unit) {
    Sheet(site.text("name") ?: "", shut) {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            site.held("search")?.let { search ->
                var typed by remember { mutableStateOf("") }
                OutlinedTextField(
                    typed,
                    { typed = it },
                    Modifier.padding(bottom = 8.dp).fillMaxWidth(),
                    label = { Text(search.text("words") ?: "") },
                    singleLine = true,
                    shape = Corner,
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                    keyboardActions = KeyboardActions(onSearch = {
                        shut()
                        pages.open(searched(search.text("to") ?: "/", listOf((search.text("name") ?: "") to typed)))
                    }),
                )
            }
            val go = { link: JSONObject ->
                shut()
                val press = link.held("press")
                if (press == null) link.text("to")?.let(pages::open)
                else if (entry != null) pages.send(entry, "site", press.sends(), to = press.text("to"))
            }
            for (link in site.all("header") + site.all("sidebar")) Item(link, FontWeight.SemiBold) { go(link) }
            for (group in site.all("footer")) {
                HorizontalDivider(color = shades.line)
                group.text("title")?.let {
                    Text(it, Modifier.padding(top = 16.dp).semantics { heading() }, style = MaterialTheme.typography.titleSmall)
                }
                for (link in group.all("links")) Item(link, null) { go(link) }
            }
            if (site.has("footer_links")) HorizontalDivider(color = shades.line)
            for (link in site.all("footer_links")) Item(link, null) { go(link) }
            site.held("languages")?.let { languages ->
                HorizontalDivider(color = shades.line)
                Text(
                    languages.text("title") ?: "",
                    Modifier.padding(top = 16.dp).semantics { heading() },
                    style = MaterialTheme.typography.titleSmall,
                )
                for (choice in languages.all("choices")) {
                    Item(choice, if (choice.yes("picked")) FontWeight.SemiBold else null) {
                        shut()
                        if (entry != null) pages.send(entry, "site", choice.sends(), to = languages.text("to"))
                    }
                }
            }
        }
    }
}

@Composable
private fun Item(link: JSONObject, weight: FontWeight?, press: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable(role = Role.Button, onClick = press).padding(vertical = 12.dp),
    ) {
        Text(link.text("words") ?: "", fontWeight = weight)
    }
}

@Composable
private fun Shown(pages: Pages, entry: Entry, inside: PaddingValues) {
    val page = entry.page
    val trouble = entry.trouble
    if (page == null) {
        Column(
            Modifier.fillMaxSize().padding(inside).padding(20.dp),
            Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
            Alignment.CenterHorizontally,
        ) {
            if (trouble == null) {
                val says = words(R.string.app_loading)
                CircularProgressIndicator(Modifier.semantics { contentDescription = says })
            } else {
                Text(saying(trouble))
                if (pages.waiting.all.isNotEmpty()) Hint(words(R.string.app_waiting))
                Pressed(words(R.string.app_try_again), "secondary", fill = false) { pages.read(entry) }
                if (trouble == Trouble.TOO_OLD) Plain(words(R.string.app_open_browser)) { pages.outside(entry.at) }
            }
        }
        return
    }
    val doing = Doing(pages, entry)
    val owns = remember(entry) { Owns() }
    DisposableEffect(owns) { onDispose(owns::end) }
    LaunchedEffect(page) { owns.only(documents(page)) }
    CompositionLocalProvider(LocalOwns provides owns) { Drawn(doing, page, inside) }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Drawn(doing: Doing, page: JSONObject, inside: PaddingValues) {
    val pages = doing.pages
    val entry = doing.entry
    val trouble = entry.trouble
    PullToRefreshBox(
        isRefreshing = entry.loading,
        onRefresh = { pages.read(entry) },
        modifier = Modifier.fillMaxSize().padding(inside).imePadding(),
        contentAlignment = Alignment.TopCenter,
    ) {
        LazyColumn(
            Modifier.fillMaxSize(),
            entry.scroll,
            PaddingValues(top = 24.dp, bottom = 40.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            page.held("site")?.let { site ->
                val notices = listOfNotNull(site.text("notice")).map { it to null as String? } +
                    site.all("notices").map { (it.text("words") ?: "") to it.text("to") }
                if (notices.isNotEmpty() && pages.open.size == 1) {
                    item { Notices(notices, pages) }
                }
            }
            if (pages.waiting.all.isNotEmpty()) {
                item {
                    Box(Modifier.padding(horizontal = 20.dp).padding(bottom = 16.dp).semantics { liveRegion = LiveRegionMode.Polite }) {
                        Hint(words(R.string.app_waiting))
                    }
                }
            }
            // What was refused in a dialog is said there.
            val refused = page.text("refused").takeIf { entry.asking == null }
            if (trouble != null || refused != null) {
                item {
                    Box(Modifier.padding(horizontal = 20.dp).padding(bottom = 16.dp).semantics { liveRegion = LiveRegionMode.Polite }) {
                        Alert(if (trouble != null) saying(trouble) else refused ?: "")
                    }
                }
            }
            val all = page.all("parts")
            // What says why something was refused, and which step this is, is above the title.
            val above = all.takeWhile { it.text("kind") == "alert" || it.text("kind") == "step" }
            parts(above, doing)
            page.text("title")?.let { title ->
                item {
                    Text(
                        title,
                        Modifier.padding(horizontal = 20.dp).padding(top = if (above.isEmpty()) 0.dp else 16.dp)
                            .widthIn(max = 640.dp).fillMaxWidth().semantics { heading() },
                        style = MaterialTheme.typography.headlineMedium,
                    )
                }
            }
            parts(all.drop(above.size), doing)
        }
    }
}

/** What the app has to say on its first page. */
@Composable
private fun Notices(all: List<Pair<String, String?>>, pages: Pages) {
    Column(Modifier.padding(horizontal = 20.dp).padding(bottom = 16.dp).widthIn(max = 640.dp).fillMaxWidth()) {
        for ((says, to) in all) {
            if (to == null) Hint(says) else Plain(says) { pages.open(to) }
        }
    }
}
