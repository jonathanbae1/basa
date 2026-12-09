// The one module of the editor's core: the WebAssembly loader and the typed surface of
// `crates/wasm/js/core.ts`. Nothing is copied: the facade modules next to this
// file (`model.ts`, `search.ts`, `markdown/parse.ts`, ...) re-export the names the editor imports, under the
// paths the editor imported before the swap, and this file is the only place that names the crate's source.
//
// `initCore()` must have resolved before any facade function is called, and before a module that reads a
// constant (`COLORS`, `VIEW_TYPES`, ...) at load time is imported: the constants are live bindings that
// `initCore` fills. `src/main.tsx` and `src/test-setup.ts` both await it first.
export * from '../../../crates/wasm/js/core';
