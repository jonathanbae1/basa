# Search and link index fixture

The input vault has fifteen pages with parent-child relationships, resolved and unresolved wikilinks, aliases, heading fragments, embeds, Markdown links, tags and an isolated page. Expected JSON files describe paths, links, backlinks, tags, graph edges and search results. Search ranking can depend on file timestamps.

The vault index integration tests compare the indexed vault with these expectations. App search tests and FFI tests also use the input vault.
