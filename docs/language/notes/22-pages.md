---
title: Pages, design notes
area: 22
---

# Pages: design notes

Why [Pages](../22-pages.md) is the way it is: the decisions behind it, how it fits the rest of the language and what it carried to other areas. An app author reads the area page, not this one.

## Decisions

| Question | Decision |
|---|---|
| Whether Jadpo makes pages (Richard, 2026-12-28, after two trials against an app written in Svelte) | Yes, for an app that describes them. This replaces "presentation stays in ordinary frontend code". An app without pages is unchanged, and the TypeScript client stays for anyone with a front end of their own. |
| What a page reads and sends (Richard, 2026-12-28) | The app's API routes, never a query or an action. A route's sign-in, input and output checks and business logic then always apply, and a phone app can use the same ones. The cost is a route for each page's data. |
| Where a page's words live (Richard, 2026-12-28) | In the domain's language files, under the names the page uses, as every other text in Jadpo is. No text is written in a page. |
| Which refusals a form has to answer | The kinds a person can put right by changing an answer, `not_found` among them: a form's route has no record in its path, so what isn't found is one they chose, gone since the page opened. |
| Which refusals a button has to answer | `conflict`, `invalid_value` and `rejected`, since a page could have said each first. `not_found` isn't one, as the record is the page's own; nor is a failure given only by a transition's `conflict:`, which says someone was quicker. |
| What `needs:` is trusted with | That it prevents one of the button's failures. Which rule of an action a field stands for can't be read from its code. |
| `Button.primary` and `Button.secondary` | Read only at `button:`, so an app may have a `Button` of its own. |
| A move no page offers (Richard, 2026-12-29) | Not an error. Records also move on a schedule, from another service or from a phone app, so the error would often be wrong. |
| `only:` on a general page or a board (Richard, 2026-12-29) | Not taken. The route already refuses anyone who may not see it, so it would say the same thing twice. |
| `made_for:` and `seen_by:` | From the prototype, and not asked about on their own. A page doesn't list who reads differently, as the prototype's did: policy and `waits_for:` say it already, so only the words are written. |
| Whose name words are kept under | The last part, `manager_id` or `payer`, since a language file's names are lower_snake_case. Two people whose names end alike are refused. |
| What a page can't tell | A grant through another record, or a user field of one, counts as letting someone in, so the page refuses only what is always refused. |
| `say:`, and that a stage may leave it out | From the prototype. A title is always there, so every page says something; text one language has and another lacks would tell some readers less, so then every language has it. |
| Names (Richard, 2026-12-28) | `load:`, `form:` with `on_submit:`, `if_refused:` with `back_to:`, `on_press:`, `button:`, `stages: Order.stage`, `load_one:` on a board, `only:`, `supported_platforms:` and `platform_overrides:`. |
| Pages that update by themselves | `refresh_on:` names a `WEBSOCKET` route of the app. A message only says that something changed, and the page is read again from its own route, so policy and the route's output apply to everything shown, and no second way of drawing one card is needed. That is why a board takes no `load_one:`. Agreed (Richard, 2026-12-29). |
| What signing out does to a kept record | Nothing: it is held for the browser, not for whoever is signed in. Agreed (Richard, 2026-12-29). |
| A press made offline | `keep_offline: true`, off unless written, since a late press can be wrong, as paying is. The page never shows it as done before the server says so. Agreed (Richard, 2026-12-29). |
| Who may open a page (Richard, 2026-12-28) | It follows from its routes. `only:` narrows it and never widens it. |
| What `platform_overrides:` may change | What a page shows and asks: a whole part, step, button, refusal or link, never a piece of one. The address, the route, who may open it and the stages are the same everywhere, since a phone's page is the same page. |
| What a missing page is told to a phone | Nothing. On the web it is a 404, and nothing in the app may lead to one, so a phone app only claims the links it has a page for. (Richard, 2026-12-28) |
| Problems on one platform | Each check runs once for each platform, and says which it is about only when it isn't about all of the page's. An app that names no platform is checked for the web alone, since the others would be told the same. |
| Generated admin screens | Still not in the language (area 16). A page does only what its routes and their policy allow, so none can change any record. |
| `Ending.goal` and `Ending.stopped`, `waits_for:` | From the prototype, and shown to Richard there; not asked about on their own. |
| A `site { }` with a language | Not needed: `locales { }` (area 10) already says which languages an app supports and which is the default. |
| What a journey's record holds | `rows:` and `each:`, as on a general page, so an order's page lists what was bought. Its `each:` presses nothing: what can be done at a stage is under that stage. Agreed (Richard, 2026-12-29). |
| A link that looks like a button | `button:` on a link, with the looks a button has, for the one place most people go next. Without it, a link is an ordinary link. Agreed (Richard, 2026-12-29). |

## Drawing

- **A page's route runs as for any caller**, and the page is made from its
  JSON, not from the record. A field the route leaves out can't leak into a
  page, and a page's request is counted against the route's limits.
- **Who the reader is** is asked of the database by the grants that name each
  person, one small read each, rather than worked out from the answer: the
  route may not return who the manager is. If a read can't be made the page
  answers 503, since a wrong guess would tell someone something untrue.
- **A button is sent to the page, not to its route.** The route takes JSON and,
  from a browser's session, a header no form can send. The page takes the form,
  checks it came from this site whoever is signed in, and calls the route as a
  client would. The route itself still reads no form, so the page is the only
  way in for one.
- **Who a button is shown to** comes from policy for its route, not from words
  on the page. It is a courtesy: the route decides again on every press.
- **A button pressed too late says so.** The record has moved on, so the page
  shows where it is now, and the failure's words above it. Showing only the new
  stage would leave someone thinking their press had done it.
- **A form keeps nothing on the server.** Its answers go to the browser and
  back with each step, since a half-filled form is someone's personal data with
  nobody signed in to own it, and would need a store, a time to live and a way
  to erase it. The cost is that closing the page forgets them.
- **A form's steps are kept by the browser alone** (`private, no-cache`, not
  `no-store`), so its Back button shows what was typed instead of asking to
  send the form again. They hold only what that person typed.
- **Sending again is a new try after a refusal**, and the same one when the
  first may have been done: a 5xx, a rate limit, or one still running.
- **Every form ends by showing its answers.** It is where someone catches their
  own mistake, and the one place that says what is about to be sent.
- **Mistakes are said by the page, not the browser**, whose own messages are in
  the browser's language, not the app's, and vanish.

Not asked about on their own: a form's address, the page that checks its
answers, seven choices as the most shown at once, and Jadpo's own words.

- **The sign-in page calls the generated routes** rather than signing anyone in
  itself, so each limit, check and event stays in one place.
- **A page opened from another site is opened twice.** The session's cookie is
  `SameSite=Strict`, so a browser leaves it out when a link in an email or a
  provider's redirect opens the page, and someone signed in looks signed out.
  When `Sec-Fetch-Site` says so, a 401 has a `Refresh` to the same address,
  which the browser asks for from this site with the cookie. Only a second 401
  goes to sign in. A `Lax` cookie would avoid it and weaken every other route.
- **A provider's button is answered with a page and a `Refresh`,** not a
  redirect: the policy's `form-action 'self'` stops a form's redirect to another
  site, and naming every provider's address there would loosen it.

## Looks

| Question | Decision |
|---|---|
| The default look (Richard, 2026-12-28, after seeing several drawn) | Neutral: near-black text on white, one brand colour, green until an app gives its own. The brand colour is for the main button, links and what is chosen. |
| A button that deletes or cancels | Outlined in red, never filled, so it can't be taken for the main button of an app whose brand is red. |
| A colour or size outside an app's design (Richard, 2026-12-28) | Refused. An app can add its own to its design. |
| A change to Jadpo's look (Richard, 2026-12-28) | It reaches an app that changed its look only when that app takes the new version. |

- **The look is inside the page**, since a file of its own costs a first visit
  another trip to the server, and the whole of it is smaller than most icons.
  Its hash is in the page's policy, so a style that got into a page some other
  way isn't used.
- **The typeface is served by the app**, at an address with its hash in it. A
  font service would learn of everyone who opened a page. Only a deployable
  that draws pages holds it. It is under the SIL Open Font License, which goes
  with it.
- **It is one CSS layer**, `jadpo`, so an app's own rule will win over it
  whatever each one's selector.
- **What is chosen and what has the keyboard** are outlined in the text's
  colour, not the brand's, which may be too pale or too like an error to see.

- **An app's CSS is checked, not rewritten.** It reads as any CSS does, so
  whoever knows CSS can write it, and what is refused is what CSS itself lets by
  in silence: a shade that drifts, a class nothing has, a misspelt name.
- **Only colours and fixed lengths go by name.** Tools that refuse every
  unnamed value are complained of for refusing `inherit` and one-off sizes.
  Words, percentages, and lengths that follow the text or the window are left
  alone, and a one-off takes a line in `theme:`.
- **Lines up to 3 pixels wide need no name,** since `1px solid` is how a line is
  drawn, not a spacing someone chose.

## General pages

| Question | Recommendation, to confirm |
|---|---|
| What a page without stages is called | `page`, in `pages/`: the word everyone has for it. |
| What it is searched by, and what a row opens | `find_by:` and `each: { goes_to: }`. |

- **A search is the page's query,** so the address holds it: it can be shared
  and gone back to, and a reload repeats it. What the page didn't ask for is
  left out of the route's query, since mail programs add to links.
- **How many there are is a route of its own,** `found: GET /recipes/count`,
  since counting reads every row that fits and only some lists are worth that.
  A `Page` that always counted would make every list pay. `found:` is agreed
  (Richard, 2026-12-29).
- **More rows are a link, not a number of pages.** The queries page by a
  cursor, which knows only what comes next, and counting every row costs as much
  as reading them.
- **Links are checked against the app's pages,** so an address can be changed
  safely.

- **What someone is about to send is listed under `check:`,** with a route of its
  own, as `load:`, `rows:` and `each:` do on a page. The words for that step are
  under `check:` already. `check: { load: rows: each: }` is
  agreed (Richard, 2026-12-29).
- **An earlier answer fills a route's `input:` as well as its path,** by the same
  name. An enum still can't be in a path, so a price that depends on one can now
  be worked out, and the rule for addresses is unchanged.

## An app's own components

For the owner to confirm:

| Question | Recommendation, to confirm |
|---|---|
| Its names | `component`, with `takes:`, `calls:` and `settings:`, and `component:` on a page. |
| Whether `calls:` lists the id in the route's path | Yes. The declaration then says all a script sends, and the page's route is checked against it. |
| How its HTML loops | `{{ for }}` and `{{ /for }}`, as emails do. Richard chose the closing words over `{{ end }}`, which didn't say what it ended. A second way to write the same thing would be one more to learn. |
| Who draws the title | The page, so every page has one heading in the same place. |
| Where a journey has one | On the journey, at every stage. A stage of its own would say the same component again at each stage that shows it, and what a component shows already depends on what it is given. |
| A value that may be `none`, in a template | `{{ if (note != none) }}` lets the block write `note`, in a component, an email and a document. An action uses `match`, which names the value; a template changes nothing it reads, so what its `if` asked still holds, and a name for it would say nothing new. Waiting for Richard to confirm. |
| A photo in one | `{{ garment.photo.url }}`, the link the route already sends, and only that may start an `<img>`'s `src` or an `<a>`'s `href`. Waiting for Richard to confirm. |
| How its script starts | `function start(...)`, not `export default`. An export needs a module, or the file rewritten, and what is served should be what was written. |

- **A form's question keeps Jadpo's own choices underneath** the component that
  draws it, rather than the component holding the answer. Forms work without a
  script, and what checks and sends an answer stays in one place. To confirm:
  `component:` beside `from:`, and `answer`.
- **A call goes to the page, not to the route.** The page's plan says which
  route each name is, so a browser chooses among a page's own calls and nothing
  else. It also gets the check on where a form came from, which a route called
  directly doesn't make.
- **The script's file is let in by its hash,** never by `'self'`, which would
  let in whatever else the app serves, such as an upload.
- **The check on the script is a small reader of its own.** A whole JavaScript
  parser would be exact, and brings many crates for one check. What it can't
  tell apart it refuses, such as `/` after `}`.
- **It isn't a sandbox, and says so.** A component is the app's own code, and one
  from elsewhere is reviewed like any other.
- **Classes in the script are read loosely:** any word in quotes counts. Refusing
  a class that is real is worse than missing one that is misspelt.

## Photos

| Question | Recommendation, to confirm |
|---|---|
| How a page shows a picture | `photo:`, naming a `File` field as `rows:` names a list. In `show:` it would sit among named facts, and have no place for what it shows. |
| Whether what it shows must be worded | Yes, always. A picture nobody describes is lost on whoever can't see it, and is the most common fault on the web. |
| When it is loaded | With the page. Loaded on scrolling, it could ask for a link that has already ended. |
| How a page's photo changes with a choice (Richard, 2026-12-29) | `follows:` in the photo, naming the answer. Written rather than assumed, since a choice's picture isn't always of the same thing: the paper a present is wrapped in, say. |
| How a page has several photos (2026-12-29) | `more:` in the photo, naming a list its route returns and the file in each. A `photos:` of its own would leave two ways to write the first one, which `follows:` and a list's rows need alone. |
| How people move through them | A strip that scrolls, and links to each part of it. It works with no script, by touch, mouse and keyboard. |
| How a price is written | `price:`, with `was:` inside. As a named fact in `show:`, a price looks like any other detail, and an old one couldn't be crossed out. It is `price:` in a field's choices too. |
| Whether an old price needs words | Yes. Many screen readers don't say that text is crossed out, so a page would read out two prices. |
| When choices are small buttons | When every name is 12 characters or fewer and none has a price, up to 16 of them. Decided by Jadpo, so there is nothing to write, and one long name makes them a list again. |
| Whether the address changes with the choice, so sharing it opens it chosen | Not yet. |
| How a list opens a page with a choice made | `chosen: [dye_id]` beside `goes_to:`. The word waits for Richard to confirm. An address with `?dye_id={id}` in it was the other way: it would be the only address in Jadpo with a query, and would say nothing about what the page does with it. |
| How a record's page links to another record | The placeholder in the link's address, as in a row's `goes_to:`. No new word. |
| What an address may choose | Only a question some row's `chosen:` names, and only one answered from a list. A link can't put words in someone's form for them to send. |
| Which other sites a page may load one from | Every store of files the app has with an address of its own, not only those of the pictures on it: a page that updates itself is held to the policy it was opened with. |

## What a page is about

| Question | Recommendation, to confirm |
|---|---|
| Whether every page must have a `description:` | No. Its `say:` is used without one, so most pages need nothing written twice. |
| Whether a journey has one | No. It is one person's, and a card that says what they ordered would tell whoever they send the link to. |

## Asking first

| Question | Recommendation, to confirm |
|---|---|
| How a dialog is written | `dialog: Dialog.center` or `Dialog.side` on the button that opens it. A dialog of its own would be a second thing to name, and what it holds is always what its button does. |
| How a red button is written | `button: Button.destructive`, the name most sets of components use. |
| Whether a red button always asks first | No. Whoever writes it knows whether the press can be undone, and a question asked every time stops being read. |
| Whether a press outside closes one | Yes. What was typed is kept, so nothing is lost. |
| What the button inside says | What the one outside says, never "Yes" or "OK", so it is clear without reading the question. |

- **The browser opens it,** by `command` and `commandfor`, which Chrome, Firefox
  and Safari all have since December 2025. Jadpo's script does the same in an
  older one, so a page with a dialog is sent it.

## Saying that it worked

A press is answered with a redirect, so that loading the page again never sends
it twice. What to say has to outlive that redirect, and a cookie does, with or
without a script. It holds which button was pressed and none of its words, so
nobody can plant a message of their own in it: the worst a made-up one can do is
show something the app says anyway. It lasts 30 seconds, and the page that says
it lets go of it.

It is worded beside the button and has no declaration of its own, because a page
has nothing to decide about it. Jadpo doesn't make up "Done" where there are no
words, since most presses lead to a page that is plainly the answer.

| Question | Recommendation, to confirm |
|---|---|
| How a message after a press is written | `done:`, among the button's words. |
| How a line for everyone is written | `notice:`, among the site's words, so changing an offer touches no page. |
| Whether a loading shape or a turning ring is written | No. A page arrives whole, and a button knows when it is busy. |

There is no word for asking about cookies: Jadpo sets none that need asking
about, and a banner nobody needs is one more thing in the way.

## Getting around

| Question | Recommendation, to confirm |
|---|---|
| What links down the side are called | `sidebar:`, beside `header:` and `footer:`, the name most sets of components use. |
| How breadcrumbs are written | `breadcrumbs: true` once for the app. Addresses already say what is above what, but not every site wants them. |
| How a search on every page is written | `search:` with the address of a page that is searched already, so there is one search and not two. |
| Whether a choice of language is written | No. An app finished in two languages has it, since nobody could otherwise change what their browser asks for. |
| Whether it changes the address | No. A link someone shares opens in the language of whoever follows it. Search engines are then shown one language, which an app that needs more will say. |

A list of commands under a key press, as some apps have, is left out. It needs a
script on every page and helps people who already know the app.

## Menus, filters and hints

| Question | Recommendation, to confirm |
|---|---|
| Whether a menu is written | No. A row has one when it has more than two buttons, which Jadpo can count. |
| Which button stays outside it | The first written, and any that asks something in the row. |
| Whether folding a search away is written | No. Three answers or more fold on a phone and never on a wider screen. |
| How an explanation is written | `hint:` under the field's name in the language file, the word a form's question has already. |
| What Jadpo says for them | "More" and "Filters", which an app can word its own way. |

- **The browser opens menus and hints,** by `popover` and `popovertarget`, so
  they need no script. It puts them beside their button where it has anchor
  positioning, and in the middle of the page where it hasn't.
- **A dialog a menu opens is outside the menu,** which closes as the dialog
  opens. Its focus goes back to the menu's button.

## A page of words

| Question | Recommendation, to confirm |
|---|---|
| How it is written | A `page` with no `load:`. Another word for it would be one more to learn, for something that differs only in what it leaves out. |
| How a long page is divided | `sections:`, names whose headings and text are in the language files, as every other word is. |
| How folding and tabs are written | `layout: Layout.accordion` or `Layout.tabs`, one item for sections and for a record's texts. Jadpo can't tell which suits a page, so it is written. |
| Whether opening one closes the others | No in an accordion, so two can be compared. In tabs, yes. |
| Bold, lists and links within the text | Not yet. A language file is translated, and markup in it is easily broken. An app that wants a page laid out its own way has components. |

## A front page

| Question | Recommendation, to confirm |
|---|---|
| Where the app's own pictures are | `domains/<domain>/pictures/`, named in quotes with how they end. Nobody uploads them, so they are in the code, are reviewed with it, and need no store. |
| What makes the top large | `picture:` on the page itself, beside its title. A picture is what a large top is for, so nothing else asks for one. |
| The title over the picture | No, beside it. Words over a picture are hard to read on some part of it, on some screen. An app's CSS can put them there. |
| Smaller copies for a phone | Not made. `phone:` names one, which can also be cropped to fit. Making them would need a picture library in every build. |
| How a section gets a picture, links or records | `sections:` is a list of names, or a block that says what each has: `picture:`, `load:` with `each:`, and `links:`, the same names a page has. |
| How many records a section shows | As many as its route returns. A number in the page would fetch more than is shown, or hide that the route has a limit of its own. |
| When a section's route fails | The page without that section. A front page is the last that should show an error. |

## A header and footer

| Question | Recommendation, to confirm |
|---|---|
| Where they are declared | `application { site: }`, with `header:` and `footer:`. They belong to the whole app, as its brand colour does. |
| Where their words are | `shared/translations/`, under `site`. A domain's file would make one domain the owner of every page. |
| What a phone shows | A button, "Menu", when two or more links can go behind it. It is a `details`, which needs no script. A link with a number stays in view, since the number is why someone looks. A browser that can't show a closed `details` in a row keeps the button at every width. Waiting for Richard to confirm the word. |
| Who sees a link | `shown_to: Viewer.signed_in` or `Viewer.signed_out`. It never decides who may open the page: that follows from its route. Waiting for Richard to confirm the names. |
| How someone signs out from every page | A button there, `on_press:` with `goes_to:`, as a page's own button is written. Its route is the app's, so an app decides what else signing out does. Waiting for Richard to confirm. |
| When who is signed in can't be told | The page is drawn as for someone signed out. |
| Whether one of the links can look like a button | No. The same button on every page would draw people from what each page is for. |
| Something in the header that changes, such as how many are in a basket (Richard, 2026-12-29) | `count:` on the link, with `from:` and `name:` as what someone agrees to has. When its route refuses or fails, the link says its plain words and the page is still drawn. |
| What the link says with a number | Words of its own, `count:`, used when there are any. A number put after the plain words by Jadpo would read wrongly in some languages. Waiting for Richard to confirm. |
| What it costs | One more read on every page. A page view is one request to whoever opens it, however many routes it calls (2026-12-29): a shop's list used three of a visitor's 120 a minute, so an office sharing an address ran out after 40 views. |

## The site's icon

| Question | Recommendation, to confirm |
|---|---|
| Where it goes | `icon.png` beside `app.jadpo`, as `app.css` is. Its name says what it is, so nothing in `site:` has to. Waiting for Richard to confirm the name. |
| How many files | One. Browsers and phones make a large square smaller well enough. A drawing, `icon.svg`, can come later: phones don't take one for a home screen. |
| An app with none | Has no icon. Jadpo's own would say the site is Jadpo's. |

## Side by side

| Question | Recommendation, to confirm |
|---|---|
| One word or several | `layout:` for all of them, since a page has one. `Layout.columns`, `Layout.grid` and `Layout.messages` join `Layout.accordion` and `Layout.tabs`. Waiting for Richard to confirm the names. |
| Whose message is whose | The field that is the `id` of whoever signs in. An app would otherwise return a `Bool` that is different for each reader, which it could get wrong. |
| How many columns | As many as fit. A number would be wrong at every other width. |
| A place on the page | A link where `show:` has it. A map, `map:`, is asked for on its own, since a map service then learns who opens the page. |
| Which map the link opens | OpenStreetMap: no key, no account and the same everywhere. Waiting for Richard to confirm. |
| Cookie names in development | Without `__Host-` in `jadpo dev`, when the address is this machine's own. A deployment keeps it whatever address it is asked for by. Safari takes no such cookie over plain HTTP, so a basket was always empty there. |

## Maps

Chosen by Claude, for Richard to confirm.

| Question | Recommendation, to confirm |
|---|---|
| Where a journey says it | `map:` in the journey, for every stage, and in a stage, in place of the journey's. |
| Where a board says it | `map:` beside `show:`, above the cards. A board's `each:` is about the rows inside a card, and a map in every card would be too much to read or to fetch. |
| Which cards have pins | Those being shown, so picking a stage changes the map as it does the cards. |
| A section of a front page | `map:` in its `each:`, as in a list. |
| How a pin is known when a page changes | By the page its row opens, or else its name. Its place in the list changes with the order. |
| When a map moves by itself | Only until its reader has moved it, and only when a pin has left the view. |
| Whether a moved pin is read out | No. A van moves every few seconds, and the page's words say what matters. |
| The name `maps:`, with `light:`, `dark:`, `sites:` and `credit:` | In `application { }`, beside `theme:` and `site:`, since one service serves every page. |
| Why the addresses are in the source and not in settings | Every visitor is sent them, so they are no secret, and the compiler can hold them to what a page's policy may name. A key that differs from one deployment to the next can come later. |
| What an address may be | `https://`, a lower-case host with a dot, and a path of plain characters. Anything else could add to the policy or look like another site. |
| How `credit:` is written | A link for each maker, its words under `maps:` in `shared/translations/`, as `site:` has its links. It is needed, since nearly every licence asks. |
| Whether the styles' own sites go in `sites:` | No, they follow from `light:` and `dark:`. |
| A service named beside OpenFreeMap | No. Naming one takes the other out of every policy, so visitors need telling of one. |
| A page as data | Says the places and not the service, since a phone has its own maps. |

## Showing records

| Question | Recommendation, to confirm |
|---|---|
| When a list is a table | When `show:` has two fields or more. A page never says "table", since the same list is rows on a phone. |
| What its headings do | They sort where `sort:` already has an order by that field. A page's words name the orders for a phone, which has no headings. |
| What colours a tag | The journey that follows the stage. Any other enum is grey: a colour picked by its place in the list would mean nothing, and change when a value is added. |
| How Jadpo knows a picture is of a person | The `id` beside it is the id of the entity people sign in as. Someone the app only keeps a record of, such as a customer with no account, has a square picture. |
| `timeline:` | It names the field that lists the stages. Jadpo doesn't keep when each stage was reached, and a page can't show what its route doesn't return. Waiting for Richard to confirm the word. |
| `chart:` with `across:` and `up:` | They say which field goes which way. Whether it is a line or bars follows from the first. Waiting for Richard to confirm the words. |
| A chart of more than one set of numbers | Not yet. Two lines need a key and colours that everyone can tell apart, and no page needs one. |
| Numbered pages | Not yet. A `Page` holds a cursor and no count, so nothing can say how many pages there are or open the ninth. Splitting a `List` into pages would read every row for each. It needs a `Page` that counts, which is area 6's. |
| A tree of records | No. No page of ours has records inside records of the same kind. A list whose rows open the next page down does it with what there is, and is easier on a phone. |

## Related areas

- **Area 1:** `journeys/` is one of a domain's folders.
- **Area 5:** a journey's stages are the values of the enum field its
  entity's lifecycle changes.
- **Area 7:** pages call routes by method and path; a page and a route at one
  address clash.
- **Area 10:** a page's words are a nested block in a language file, where
  nesting was only for enum values and plural forms.

## A time in its reader's zone

| Question | Recommendation, to confirm |
|---|---|
| How a page learns the reader's time zone | It doesn't. No browser sends it, so the page's script writes the time again in the browser, and with no script the time is in UTC and says so. |
| Why not keep the zone in a cookie | The first page would still be wrong, and a cookie that isn't needed has to be asked for in some countries. |
| Which times | An `Instant` in `show:`. A sentence with a time in it may be worded around UTC, and a choice's name has to match what the server answers with. |

## Sending a file (chunk PG14)

| Question | Recommendation, to confirm |
|---|---|
| Which way a file goes | Through the app, on every store, as the browser's own form sends it. A page that sent it straight to the store would need JavaScript, and a policy that lets it send to another site. A client app still sends its files straight to the store. |
| `from:` on a file | The same word as a choice's, naming a route that gives a slot. The route is an ordinary one, so its sign-in, policy and limits are written once, for a page and a client app alike. |
| When nothing is stored | When the sender is over a limit, the form came from another site, the page doesn't ask for the file, the route refuses it, or its size or type is wrong. When only another answer is wrong the file is kept, so nobody chooses it again. |
| Who may use a file that waits | The browser that sent it, signed in or not, by a cookie with a random number in it. A signed-in person's file stays theirs, since only their browser has the cookie. |
| Files waiting to be put on S3 | Held in memory, 200 MB at once on a server and 20 MB in an isolate, and refused past that with "try again". Several from one sender have half of it at most. |
| How slowly a file may come | 300 kB in every 30 seconds, for an hour at most: a poor phone connection keeps up, and a sender who hardly sends isn't waited for. The rest of a form has 30 seconds in all. One held in memory has 20 minutes, and 5 once 10 MB has come, so a large one doesn't hold the room for long. |
| How many files at once | Eight from one person, or one address when nobody is signed in, so an office that shares an address still can. |
| Several files in one answer | Later. |
| Pressing twice without JavaScript | The second press sends a second file, and is refused as a changed repeat, so the thing is done once. |

## A picture for sharing (chunk PG13)

| Question | Recommendation, to confirm |
|---|---|
| Which picture | The page's `photo:`, or its `picture:`. Nothing new is written, since a page with a picture has already said which one stands for it. |
| Where the app's address comes from | `browser_session: { origin: }`, or `site: { origin: }` for an app that has none. Both at once are refused, so they can't differ. |
| Who the lasting address answers | Nobody signed in, even when the request has a session. What draws a card has none, so this shows what a card will, and no session is spent on it. |
| What it answers with | A redirect to a link made then, kept by no cache. The file still comes from its store. |
| A journey | None. It is about one person's own. |

## Drawing parts of a page, and movement

| Question | Recommendation, to confirm |
|---|---|
| Which parts an app can draw itself | `replaces:` with `Part.card`, `.row`, `.tag`, `.price`, `.header` or `.footer`. Each keeps what Jadpo knows, as pieces the template places: links, buttons, names for screen readers. |
| What a header or footer may leave out | Nothing the site has. A search box lost to a redesign is lost for everyone, and the compiler can tell. |
| Whether a component needs a script | Only for `calls:` and `settings:`. A chart that only draws has none, so it is right with no JavaScript. |
| How a bar has its size with no script | `data-share` and `data-of`, which `app.css` is given as `--share`. A page's policy refuses `style`, and letting it in would let in whatever anyone managed to write there. |
| How an icon is given | `icon: "shop/basket.svg"` on a link of every page, drawn as a mask in the link's colour, so one file does for light and dark. The words always stay. |
| SVG pictures | Wherever a picture of the app's own is, but for the card a message shows of a link, which nothing draws an SVG on. Opened by itself, one is served with a policy that runs nothing. |
| Which movements are built in | Those with at least two different uses: a fade between pages (a shop, a dashboard), rows and cards one after another (a list of products, a dashboard's panels), sections as they are scrolled to (a front page, a long article), a bar that grows (a chart, how much of a goal is raised), a number that rolls (a dashboard's totals, a front page's figures), and something coming in from the side (a message, a row of a feed). |
| Which are left to `app.css` or a script | A circle that opens a page, a title letter by letter, a marker sliding down a sidebar, a picture flying to its place, a line drawing itself, and a card lifted when it is pointed at, which is one line of CSS. |
| How movement is asked for | `theme: { motion: { pages: lists: sections: } }` for what Jadpo draws, and `data-motion` in a component. Nothing moves unasked. |

## Made for everyone (chunk PG19)

| Question | Recommendation, to confirm |
|---|---|
| Where Jadpo's own pages are checked | In the tests that draw them, so each new kind of page is held to it with nothing to add. `crates/jadpo-cli/tests/page_quality.rs` keeps every page a test is sent. |
| Whether anything is timed | Nothing. A busy machine would fail a page that is right. Sizes, and what a page waits for, are the same every time. |
| How large a page may be | 60 KB compressed, and 20 KB for its style. The largest a test draws is well under both, and either number is one line to change. |
| What finds the faults | axe-core, at one version, kept by its hash. By its makers' own count such checks find a little over half of what is wrong, so a person still tries a page. |
| What is refused in an app's component | Only what is never right: a picture, a question or something to press with no words, and a `tabindex` above 0. An error, not a warning, since the fix is a few words. |
| What an app's CSS and scripts do | Only a browser can tell, so a command of its own opens one: `jadpo pages check`. `jadpo check` and every other command need none. |
| How much a component may load at once | 1,000 KB of the app's own pictures, as much as one may be. `loading="lazy"` leaves one out. |
| A photo someone sent | It has room kept in a shape of 4 by 3 until it arrives, since Jadpo doesn't keep a file's width and height. One of another shape still moves what is under it a little. |
| What `jadpo pages check` holds a page to | What Jadpo's own pages are held to, by one script both run, `quality.js`, so the two can't drift. |
| Which pages it opens | Every page whose address has no blank, then those they link to. A list of a thousand records leads to a thousand pages drawn alike, so three addresses of a page are enough, and 100 in all. 300 are asked for at most, since a page can send on to another address every time. |
| Which links it never follows | One that saves a file, signs someone in or out, or leads to anything but a page of the app. |
| A page no address was found for | Listed with how to name one, and not a fault: most likely the database is empty or someone has to be signed in. |
| How it keeps from changing anything | Only a `GET` reaches the app, and every transaction is rolled back where it would commit, the runtime's own among them. Work left for after a response, such as events, visits and mail, is never run. Files are read and never written, and mail is kept nowhere. |
| How it keeps from sending anything | No connection is given a way to connect. Providers and `ai` are answered by their fakes, sandbox or not, and no answer scripted for `jadpo dev` is used up. Redis is this process's memory, empty at first. |
| How `--as` signs someone in | A value made for the run stands in for the session's cookie, and the process answering the pages knows whose it is. No session is kept, and the browser never has the value, so a page's script can't read it. |
| Who its server answers | Only the browser the check opened, which can reach nothing else. |
| Which language | The app's default one. A page is laid out alike in the others, and each would take as long again. |
| Which screens | A phone's width in light and a desktop's in dark, with movement turned down. Each colour scheme is then seen once, at half the time of all four. |
| How faults are grouped | One fault for the same element on several pages, and one for every element of the same name and classes with the same two colours, since one line of CSS puts them right. |
| Where axe-core comes from | npm, the first time it is needed, at one version and only with the SHA-512 Jadpo names. It is MPL-2.0, so `jadpo` doesn't carry it. |
| Whether `jadpo ci` runs it | No. It needs a browser and a database with something in it, and a CI job may have neither. |
| An app that keeps records in D1 | Refused, as the command draws pages only from PostgreSQL. |

## Showing a result at once, and longer offline (chunk PG20)

Richard asked for a way to say whether a press has to be confirmed first, and
agreed to build it (2026-12-31). The rest is chosen by Claude, for Richard to
confirm.

| Question | Recommendation, to confirm |
|---|---|
| The names | `show_at_once:` with the fields that change, and `Row.gone`. |
| Whether it comes with `keep_offline:` | No, each is asked for on its own. A press kept for later isn't shown as done unless the button says so. |
| Who works out what is shown | The server draws it ahead, from the same record with those fields changed, so wording, tags and buttons are as they will be. A script that changed the page itself would be a second way of drawing it. It costs a copy of the row for each such button. |
| What can be shown | A `Bool`, an enum's value, `none`, or the row gone. A number that goes up by one, or words someone typed, can come later. |
| When the server refuses | The row goes back, and the reason stays with the button's name before it until the next press. The row may have moved, so the reason alone wouldn't say what it was about. |
| Journeys | Refused. A journey's page tells someone where their order has got to, and must not say so early. |
| How long an offline press is kept | 7 days for someone signed in, and the server knows its key for 8, so it is never done twice. With nobody signed in, 20 hours as before, since nothing tells one person at a device from the next. |
| Where it is kept | In the tab, as before. Kept past the tab closing, what someone typed would stay on a device others use. |
| A shared device | Signing out lets go of what is kept, and it is sent only in the session that made it. |

## A page as data (chunk PG22)

| Question | Recommendation, to confirm |
|---|---|
| Where an app asks | At the page's own address, with an `Accept` of its own, `application/vnd.jadpo.page+json`. A second address for each page would need its own policy and its own links. |
| How it says where it is | `platform=ios` or `platform=android` beside the type. A `User-Agent` is guesswork. |
| How an old app goes on working | `version=1` beside it. A server that no longer has a version answers 406, so the app can ask its reader to update. |
| Which code a 406 has | `invalid_request`. A code of its own would refuse an app's own `NotAcceptable` failure. |
| What of a component an app wrote | Its values, and a mark that it is for a web view. Its HTML means nothing without the app's CSS and script. |
| What is left out | Whatever is off, empty or unsaid, which is most of it. |
| How it is kept the same as the HTML | Both are written from one description, and each page a test is sent is asked for as data too and compared. |

## Signing in and sending from an app (chunk PG23)

| Question | Recommendation, to confirm |
|---|---|
| What an app keeps | An API token, which area 8 already has for an app's own mobile clients. It lasts 30 days. A cookie would need a second secret beside it, which is there only because browsers send cookies by themselves. |
| How it is given one | By `/sign-in` itself, asked for as data. An app that can draw a form needs nothing more, and the code is traded by the route that already does it, with its limits. |
| Which ways in | The code in an email. A provider and a passkey each need something of the phone's own, so they have a chunk of their own. |
| What follows a press | 200 with `goes_to` or `leaves_for`, in place of 303. HTTP libraries differ on whether a redirect keeps the token, and would follow one to a payment site. |
| A press from an app with no `Origin` | Allowed only when it asks for a page as data and has no `Sec-Fetch-Site` either. Every browser sends `Origin` when it posts, and a page on another site can't leave it out. |
| The words of `done:` | Told in the same answer. A browser is sent a cookie to show them on the next page. |
| Session cookies | Never sent to an app, so it can't end up with two sessions. |
| A guest's basket | Still a cookie, which the app keeps. It isn't a secret that signs anyone in. |

## An app for Android (chunk PG24)

Richard chose Android before the iPhone (2027-01-01). The rest is chosen by Claude,
for Richard to confirm.

| Question | Recommendation, to confirm |
|---|---|
| The names | `phone_apps: { android: { application_id: } }` in `app.jadpo`, and `jadpo pages android` with `--site`. |
| What is made | A whole Android project, whose Kotlin is the same for every app. Only the name, icon, colours, words, id and site are written for one. So a page changed on the server needs no new app. |
| Where it goes | `build/android`, written again each time and never edited. An app someone wants to change by hand is a different product, and would stop being kept up to date. |
| Whether Jadpo builds it too | No. Android's tools are large and change often, and the project carries Gradle's own small starter, which fetches the rest. |
| What it is drawn with | Jetpack Compose and Material 3, Google's own. A page then has the phone's questions, menus and way back with nothing to keep up, and is read aloud as other apps are. |
| What else it is made of | Nothing but those, Kotlin and Google's library for passkeys. Pictures, requests and JSON use what every Android phone has, so there is little to update. |
| Which phones | Android 8 and later, which is nearly all of them. |
| Which site it reads | One, fixed as it is built, over `https://`. Only `http://localhost` is let through without, for `jadpo dev`. The token is sent nowhere else, and no redirect is followed. |
| The version | The minute the commit was made, which the Play Store needs to go up each time, and its date for people to read. |
| Apps nobody could sign in to | Refused by `jadpo check` when the pages sign people in and there is no `api_token:`, or neither `magic_link:` nor `providers:`. |
| What someone types | Kept when a press fails, when they sign in on the way, and when the phone closes the app behind them. |
| A page that updates by itself | Read again every 10 seconds while it is looked at. A socket would use more of the battery, and needs code of its own. |
| A table on a narrow screen | A card for each row. |
| A component of the app's own | Shown in its place, as below. |
| What keeps its colours the web's | A test that compares the app's with `look.css`. |

## Opening links in the Android app (chunk PG27)

Chosen by Claude, for Richard to confirm.

| Question | Recommendation, to confirm |
|---|---|
| The name | `certificates:` beside `application_id:`, a list of SHA-256s as Google's own tools print them. With none, the app opens no links and the server says nothing about it. |
| Who tells a phone | The server itself, at `/.well-known/assetlinks.json`, unless the app has a route there. |
| Which links | Those of the pages the app has. Each page's address is in the app, so a page with a new address needs a new version of it. |
| The link that signs someone in | Left to the browser. The app signs people in by the code. |
| A browser that keeps the page | Its sign-in page offers "Open in the app" on an Android phone, as browsers let a press out where they keep a redirect. |
| Where a link opens | Over what is open in the app, so the way back is to what someone was doing. Back from paying, the order that is open is read again. |

## Signing in to the Android app with a provider (chunk PG25)

Chosen by Claude, for Richard to confirm.

| Question | Recommendation, to confirm |
|---|---|
| Where the provider's page opens | In the phone's browser. Google refuses a web view, where an app could read what is typed. |
| The address the provider returns to | The site's own, so nothing is registered a second time. The site's page then opens the app. |
| How the browser opens the app | By its `application_id:`, as `com.leaf.shop://signed-in`. Unlike a link to the site it needs no `certificates:`, and works with `jadpo dev`. |
| Another app that takes that address | Gets a code it can't use. Only the app that began a sign-in holds what ends it, which never goes through the browser. |
| A browser that ends an app's sign-in, or an app a browser's | Refused, both ways. |
| If the phone closes the app meanwhile | It still works: what ends the sign-in is kept locked, as the token is. |
| Why a sign-in failed | The language files' words, on the web too, where it said only "This page can't be shown." |
| An iPhone | Offered no provider until there is an app for it. |

## Words that differ on a platform (chunk PG26)

Waiting for Richard to agree, above all to the first row.

| Question | Recommendation, to confirm |
|---|---|
| How it is written | `platform_overrides:` in the language file, inside the page's own words, by the platform and then nested as they are. It is the name a page's parts differ by, so there is none to learn. |
| The other way | Beside each wording, `book: "Click" { android: "Tap" }`. It is shorter, but that block holds `say:` and `hint:` already, and what differs on a platform would be spread about. |
| A language that says nothing else there | Says its own ordinary words, never another language's. Nobody is made to word a page twice. |
| Text a page has on one platform alone, such as a `say:` | Worded in every language once one has it, as any other text is. |
| What has it | Pages, boards, journeys, components and `site:`. Emails, failures and Jadpo's own text don't. |
| Saying one thing on both phones | Written twice, under `ios:` and `android:`, as what a page shows is. |

## Signing in to the Android app with a passkey (chunk PG25)

Chosen by Claude, for Richard to confirm.

| Question | Recommendation, to confirm |
|---|---|
| What it needs | `passkey:` in `sign_in:` and the app's `certificates:`. There is nothing else to say. |
| How the phone is asked | Google's `androidx.credentials`, which shows the phone's own sheet with whichever password managers someone has. |
| Which phones | Android 14 and later. Before that it needs Google's own services on the phone and a second library. An older phone isn't shown the button, and `passkey:` always has `magic_link:` beside it. |
| Whose answers are accepted | Only an app's signed with one of `certificates:`, for a sign-in an app began, and only the site's for one a browser began. |
| Adding a passkey in the app | Not offered: an API token can't add one, as before. |
| A phone with none to give | Said as for a passkey that is refused, which offers the email. |

## Components and offline presses in the Android app (chunk PG27)

Chosen by Claude, for Richard to confirm.

| Question | Recommendation, to confirm |
|---|---|
| How a component is shown | In a web view that holds the component alone, as the server draws it. The title, questions and buttons around it stay the phone's. |
| Who sends its calls | The app. The web view is given no token, keeps no cookie and opens no other page. |
| A picture in it that needs someone signed in | Not shown, since the web view is nobody. |
| When a kept press is sent | As soon as the phone says there is a connection, with the app closed too. Not after the phone has been restarted, until the app is next open. |
| Where it is kept | On the phone, locked by the key that locks the token. |
| How long, and whose | As on the web: 7 days, or 20 hours with nobody signed in, and let go of when that changes. |
