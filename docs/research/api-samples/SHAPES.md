# Live API shapes vs. DESIGN.md §4.10 / §8.6 and research.json

The 14 recorded answers named below are kept, unchanged, in `testdata/scholar/<site>/` under shorter names (for example
`wikiquote_search_seneca.json` is `wikiquote/search_seneca.json`); the copies here were removed on 2026-12-21.

Checked 2026-12-16 06:26–06:30 UTC. 14 GET requests in total, each 1 s or more apart, with SEP alone after a 5 s pause.
UA on every request: `CommonBook/0.1 (desktop app; development)`. No key, no cookies sent, no personal data in any query.
All 14 returned **HTTP 200**. Raw bodies are saved unmodified, each under 200 KB, so no trimming was needed. Response headers are in
`_response_headers.txt`. Client-identifying headers were stripped from that file: x-client-ip, the GeoIP/WMF cookies, NEL, and request ids.

| File | Request | ms | Size |
|---|---|---|---|
| `openalex_works_search_procrastination.json` | `/works?search=procrastination&per-page=8&select=id,doi,display_name,publication_year,cited_by_count,authorships,primary_location,open_access,abstract_inverted_index,relevance_score,type` | 334 | 43 KB |
| `openalex_works_search_semantic.json` | `/works?search.semantic=putting off important work until tomorrow&per-page=8&select=id,doi,display_name,publication_year,cited_by_count,relevance_score` | 941 | 2 KB |
| `wikipedia_generator_search_extracts_procrastination.json` | `action=query&generator=search&gsrlimit=5&prop=extracts\|info\|description&exintro&explaintext&exsentences=2&exlimit=5&inprop=url&formatversion=2` | 241 | 5 KB |
| `wikiquote_search_phrase_seneca_imagination.json` | `list=search&srsearch="suffer more often in imagination than in reality"&srwhat=text` | 200 | 0.6 KB |
| `wikiquote_search_seneca.json` | `list=search&srsearch=Seneca&srlimit=5` | 177 | 2 KB |
| `wikiquote_parse_sections_wikitext_seneca_the_younger.json` | `action=parse&page=Seneca the Younger&prop=sections\|wikitext&redirects=1` | 201 | 129 KB |
| `wikiquote_parse_properties_seneca_the_younger.json` | `action=parse&page=Seneca the Younger&prop=properties` | 141 | 0.2 KB |
| `wikidata_wbsearchentities_seneca.json` | `wbsearchentities&search=Seneca&language=en&type=item&limit=5` | 186 | 2 KB |
| `wikidata_wbgetentities_Q2054.json` | `wbgetentities&ids=Q2054&props=labels\|descriptions\|claims\|sitelinks&languages=en&sitefilter=enwiki\|enwikiquote` | 242 | 168 KB |
| `iep_wp_search_weakness_of_will.json` | `/wp-json/wp/v2/search?search=weakness of will&per_page=5` | 1104 | 2 KB |
| `iep_wp_search_procrastination.json` | `/wp-json/wp/v2/search?search=procrastination&per_page=5` | 895 | 1 KB |
| `iep_wp_posts_include_excerpts.json` | `/wp-json/wp/v2/posts?include=<5 ids>&_fields=id,title,link,excerpt,modified` | 395 | 4 KB |
| `openlibrary_search_procrastination.json` | `/search.json?q=procrastination&limit=5&fields=key,title,author_name,first_publish_year,edition_count,isbn,subject,ia,ebook_access` | 444 | 5 KB |
| `sep_search_procrastination.html` | `/search/searcher.py?query=procrastination` | 290 | 22 KB |

Legend: **MISMATCH**: the design or research assumption is wrong and code would misbehave. **GAP**: the design does not say
what to do. **OK**: confirmed as assumed.

---

## 1. OpenAlex

Shape: `{meta, results[], group_by: []}`. `meta = {notice, count, db_response_time_ms, page, per_page, groups_count, x_query{oql, oqo, url, order}, cost_usd}`.
The semantic response has no `x_query`, and its `meta.count` is fixed at 50.

- **OK**: `select=` works, and so does `per-page=8` (echoed as `meta.per_page: 8`). The selected fields are present: `id` (an openalex.org URL), `doi`
  (a full `https://doi.org/...` URL, or `null`), `display_name`, `publication_year`, `cited_by_count`, `relevance_score`, and `type`.
  `abstract_inverted_index` is `{word: [positions]}`. `open_access = {is_oa, oa_status, oa_url, any_repository_has_fulltext}`.
  `primary_location = {id, doi, is_oa, landing_page_url, pdf_url, source{display_name..}, license, license_id, version, is_accepted, is_published, raw_source_name, raw_type}`.
- **OK**: these headers are present on a 200: `X-RateLimit-Remaining-USD` (0.096, then 0.095), `X-RateLimit-Cost-USD` (0.001 for both keyword and
  semantic), `X-RateLimit-Limit-USD: 0.1`, `X-RateLimit-Credits-Used: 10`, and `X-RateLimit-Limit: 1000` / `X-RateLimit-Remaining: 960` (credits).
  `meta.cost_usd` repeats the cost in the body.
- **MISMATCH (minor)**: `X-RateLimit-Reset` is **relative seconds until reset** (63204 s at 06:26:36Z, which is exactly midnight UTC). It is not an epoch.
  Compute `BudgetExhausted { until }` as now + Reset rather than assuming a timestamp. Midnight UTC also works.
- **GAP**: these exposed headers are not mentioned in the design: `X-RateLimit-Prepaid-Remaining-USD`, `X-RateLimit-Onetime-Remaining`, `X-RateLimit-Cost-Required-USD`,
  `X-RateLimit-Credits-Required`. `Retry-After` is listed in `access-control-expose-headers`, so expect it on a 429 (not observed).
- **Observation**: the budget was already at $0.096 before this check's first call. Other processes on the same IP (the other workflows) had spent it.
  This confirms the design's "shared per IP" risk. Budget reads from headers are the only reliable source of truth.
- **MISMATCH (semantics)**: `search=` is rewritten server-side to `filter=fulltext.search:...` ("in the title, abstract, or **full text**", per
  `meta.x_query.oql`). It is broader than research.json's "keyword search". If precision matters, consider
  `filter=title_and_abstract.search:...`. It costs the same ($0.001; it is a search filter).
- **MISMATCH (ranking)**: `relevance_score` has incompatible scales. Keyword scores run about 170–184 (unbounded), while semantic scores are cosine values from 0 to 1 (0.80–0.97).
  Never compare or mix raw scores across the two lists. The §8.7 rank uses position-based `rrf`, which is fine, but do not let any code path use `relevance_score` directly.
- **Note**: 5 of the 8 semantic hits have `doi: null`, so dedupe falls back to `title_key` as designed. `select` cannot pick sub-fields, so `authorships`
  (institutions, affiliations, raw strings) makes up about 15 KB of the 43 KB. That is acceptable.
- **Privacy note**: `meta.notice` tells *agents* to `POST /api-keys {"email": ...}`. This must never be automated (the design already keeps it user-only).

## 2. Wikipedia (Action API)

- **OK**: `formatversion=2` gives `query.pages` as an **array**. Each page has `pageid, ns, title, index, extract, description, descriptionsource,
  fullurl, canonicalurl, touched, lastrevid, length, ...`. Five 2-sentence extracts came back with `exlimit=5`.
- **OK**: pages are **not** in rank order. The array order was index 1, 4, 3, 5, 2, so sort by `index` (1-based) as §8.6 says.
- **OK**: pagination is `continue: {gsroffset: 5, continue: "gsroffset||"}`.
- **GAP**: Wikimedia sends **no rate-limit headers** on a 200 (no `X-RateLimit-*`, no `Retry-After`). The 200/min RateGate is purely self-enforced, and
  remaining quota cannot be observed. This is the same for Wikiquote and Wikidata.
- **Note**: the bare dev UA (no contact URL) was accepted. The design's production UA with `+<project URL>` remains the requirement for the 200/min tier.
  The tier itself cannot be observed client-side.

## 3. Wikiquote (provenance)

- **OK**: phrase search works. The quoted phrase returned `totalhits: 1`, "Seneca the Younger", with the match in `snippet` (HTML `<span class="searchmatch">`).
  Shape: `query.searchinfo.totalhits` and `query.search[] = {ns, title, pageid, size, wordcount, snippet, timestamp}`. Paging is `continue.sroffset`.
- **MISMATCH**: `parse::wikiquote_search` returns `(title, snippet, index)`, but `list=search` has **no `index` field** (only generator queries do).
  Derive the rank from array position.
- **MISMATCH (important)**: section names. The Seneca page has the level-2 headings **`Quotes`**, `Disputed`, `Misattributed`,
  **`Quotes about Seneca`**, and `External links`. There is **no "Sourced" and no "Attributed"** heading. `WikiquoteSection { Sourced, Attributed,
  Misattributed, Disputed, Other }` must map `Quotes` (and all its sub-sections) to Sourced. It also needs an explicit **`About`** case:
  a quote found under "Quotes about X" is *by someone else* and must never yield `Verified` for X. Under the current enum it falls into
  `Other(..)`, and the status logic for it is undefined.
- **MISMATCH**: "capture the `**` citation line". On translated works the structure is `* original Latin` / `** English translation (the matched quote)` /
  `*** Line 5.`. Here `**` is the translation, not the citation. The citation is the enclosing heading chain
  (`Epistulae Morales ad Lucilium` > `Letter XIII: On Groundless Fears`) plus any `***` line. Build `citation_text` from the heading path plus the
  deepest following `***`/`**` reference line.
- **Classification rule**: use the **top-level (level-2) ancestor** for the category and the deepest heading for the citation/work. Work sections are
  nested at levels 3 and 4.
- **Shape details**: `sections[]` entries are `{toclevel:int, level:"2" (string), line (contains HTML, e.g. "<i>Tragedies</i>"), number:"1.2.10",
  index:"18" (string), fromtitle, byteoffset:int (UTF-8 **bytes**), anchor, linkAnchor}`. Anchors can be duplicated with a `_2` suffix. `wikitext` is a plain
  string (102 KB for this page; JSON 129 KB; 0.2 s). The wikitext contains `'''bold'''` *inside* quotes, `[[links]]`, and curly ’ “ ”. Strip
  markup and normalize quotes on the wikitext side too, not only on the user's quote.
- **NEW (recommended)**: `action=parse&prop=properties` returns `properties.wikibase_item: "Q2054"`. Add `properties` to the same
  `prop=sections|wikitext|properties` call. That gives the author's Q-ID exactly, with no ambiguous `wbsearchentities` step (see §4).

## 4. Wikidata

- **OK**: `wbsearchentities` shape is `{searchinfo{search}, search[] = {id, title, pageid, concepturi, repository, url ("//www.wikidata.org/wiki/Q2054",
  **protocol-relative**), display{label{value,language}, description{..}}, label, description, match{type,language,text}}, search-continue, success}`.
- **MISMATCH**: §8.6 step 5 says `wbsearchentities` gives "Q-ID, description, **dates**". It returns **no dates**. Dates exist only as free text inside
  `description` ("c. 4 BCE–65 CE"). Structured dates need `wbgetentities` claims P569/P570, a second request. For Seneca that response is **168 KB**
  (297 properties). Use `props=claims` only when needed, and cache only the extracted fields.
- **MISMATCH (ambiguity)**: "Seneca" returns Q2054 (the philosopher) first, but also a given name, a Roman cognomen, the Seneca people, and a US city.
  The search result carries no type. Disambiguating needs P31=Q5 from `wbgetentities`. Better: take `wikibase_item` from the Wikiquote page (§3), which
  makes `wbsearchentities` unnecessary for provenance.
- **Date format**: P569 is `{"time":"-0004-00-00T00:00:00Z","precision":8}` and P570 is `"+0065-04-12T00:00:00Z", precision 11`. Years can be **negative**, month and
  day can be **00**, and precision varies (8 = decade, 9 = year, 11 = day). Do not feed these to chrono/time parsers; parse the year by hand and honor precision.
  `sitelinks.enwikiquote.title` = "Seneca the Younger" (with `sitefilter`).

## 5. Internet Encyclopedia of Philosophy (WordPress REST)

- **OK**: `/wp/v2/search` returns a bare array of `{id, title (plain string), url, type:"post", subtype:"post", _links}`, with no excerpt, so the two-step
  design `parse::iep(json_search, json_posts)` is right. Pagination is **headers only**: `X-WP-Total`, `X-WP-TotalPages`, and `Link: <...&page=2>; rel="next"`.
- **RISK (not observed)**: WordPress's documented default for `/wp/v2/posts` is `orderby=date&order=desc`, even with `include=`. In this
  sample the returned order (36870, 35492, 34576, 34456, 25093) happens to **equal** the include order, because the search ranking was also
  newest-id-first, so the sample cannot show the difference. (Checker correction: an earlier version claimed the sample showed date-desc
  order instead of include order; it does not.) Still add `&orderby=include` or re-sort by search rank, since the default is not include order.
- **MISMATCH (excerpt shape)**: `excerpt.rendered` is HTML that **repeats the title** at its start ("History of Utilitarianism The term ..."). It contains `&hellip;`, curly
  quotes, a U+00A0, and an `<a class="more-link">Continue reading <span class="screen-reader-text">TITLE</span> &rarr;</a>`. Strip `a.more-link`
  and the leading title before html2text. `title` in `/posts` is `{rendered}`, while in `/search` it is a plain string. `modified` is site-local
  time with no zone (`modified_gmt` exists if requested).
- **Quality risk (not a schema issue)**: WordPress search ranks by title match, then by date. "weakness of will" gave 164 hits whose top 5 were date-ordered
  noise (History of Utilitarianism, Spinoza on Free Will, ...). "procrastination" gave 3 weak hits. Research.json's "ranks better than /posts?search" holds
  only for title matches. Send single concept terms (entities), not multi-word keyword strings, and rely on cb-rank to demote noise.
- **GAP**: there are no rate-limit headers, and latency was the slowest of the keyless set (0.9–1.1 s). The design gives no IEP timeout or interval; 1 req/s with a 6 s timeout is suggested.

## 6. Open Library

- **OK**: the shape is `{numFound, num_found (duplicate), numFoundExact, start, offset:null, q, documentation_url, docs[]}`. `docs[]` has `key "/works/OL…W",
  title, author_name[], first_publish_year, edition_count, ebook_access ("no_ebook" | "printdisabled" | "borrowable"; "public" was not seen here)`.
- **MISMATCH (optionality)**: fields with no value are **omitted**, not null. `ia` and `subject` were missing on 2 of 5 docs. Every field must be `Option`/`#[serde(default)]`.
- **MISMATCH (data quality)**: `author_name` has duplicates and merged strings (`["Jane B. Burka", "Lenora M. Yuen, Ph.D", "Jane B. Burka, PhD, Lenora M. Yuen, PhD", ...]`).
  Dedupe it, and drop entries that contain a comma plus a credential.
- **Payload**: `isbn` reaches **116 entries** for one work. Drop `isbn` from `fields` (Resource has no ISBN field) or cap it.
- **GAP**: there are no rate-limit headers. §8.6 gives Open Library a 6 s timeout but **no min interval**. Research says 1 req/s without a contact email in the UA,
  so set the Open Library Pacer to 1 s explicitly.

## 7. Stanford Encyclopedia of Philosophy (HTML)

- **OK**: `searcher.py?query=` gives a 200 with no redirect. `div.search_total` reads "1&ndash;7 of 7 documents found" (an **HTML entity**, not "-"). Each result is
  `div.result_listing > div.result_title > a.l`. The attribute is unquoted (`class=l`), so use a real HTML parser. The title has trailing newlines, so trim it.
  `href` = `/search/r?entry=/entries/<slug>/&page=1&total_hits=7&pagesize=10&archive=None&rank=N&query=...`.
- **MISMATCH (better than assumed)**: each result also has **`div.result_author`** (e.g. "Chrisoula Andreou") and **`div.result_url`**, whose link text is
  the clean `https://plato.stanford.edu/entries/<slug>/`. Research said the author is only on the entry page. Fill `Resource.authors` from the search page.
- **MISMATCH**: research says the snippet includes "First published <date>". It does **not** (0 occurrences). `year` is unavailable without fetching the
  entry page (`div#pubinfo`), so leave it `None` or fetch it lazily within the 5 s pacing.
- **OK**: `div.result_snippet` has `<b>` highlights, `<b>...</b>` ellipsis markers, and a ~20-line Lucene score-explanation **HTML comment** per result. Strip comments
  before text extraction.
- **GAP**: the page's own search form posts to **`/search/search`**, not `searcher.py`. The old endpoint still works, but the site is likely to migrate. Keep `Endpoints.sep` configurable
  and add a fixture test for both. Only `searcher.py` was checked. Pagination is presumably via `page=` (not tested).
- No rate-limit headers. `robots.txt` was not fetched this time; the crawl-delay of 5 comes from research.json.
- Copyright: this fixture contains SEP snippets. Keep it as a local test fixture only, and never ship or cache raw HTML in the app (matches §8.6).

---

## Summary of required design changes

1. **Wikiquote section mapping**: `Quotes` maps to Sourced. Add `About` ("Quotes about X") so it can never verify X. Classify by the level-2 ancestor.
2. **Wikiquote citation**: use the heading path plus the `***` reference line. The `**` line is often the English translation.
3. **Wikiquote search index**: derive it from array position, because `list=search` has no `index` field.
4. **Author Q-ID**: get it from Wikiquote `prop=properties` (`wikibase_item`). Use `wbsearchentities` only as a fallback. Dates need `wbgetentities` P569/P570,
   with negative years, `00` month/day and precision handled.
5. **IEP**: `orderby=include` on `/posts`, strip the more-link and the repeated title, and use entity terms for search.
6. **OpenAlex**: `X-RateLimit-Reset` is relative seconds. Never mix keyword and semantic `relevance_score`. Optionally use `title_and_abstract.search`.
7. **Open Library**: every field optional, dedupe `author_name`, drop `isbn`, and set an explicit 1 req/s pacer.
8. **SEP**: read `result_author` and `result_url`. There is no date in the snippet. Decode `&ndash;`. Keep the endpoint configurable (`/search/search` vs `searcher.py`).
9. **Wikimedia**: there are no quota headers to read. The RateGate is the only protection, and a 429 or `Retry-After` is the only signal.

## Not verified

- Any 429/402 response body or `Retry-After` format (none occurred, by design).
- The Wikimedia tier actually applied to this UA.
- SEP `/search/search` and pagination.
- Open Library `ebook_access: "public"`.
- OpenAlex with a key.
- The REST `rest_v1` endpoints (not on the design's path).
