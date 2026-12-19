// happy-dom fetches iframe pages, scripts and stylesheets by default. Mod descriptions
// embed SoundCloud and Vimeo players, so without this the tests reach the network.
// bun test runs this preload again inside each file's own window under --parallel.
const happyDOM = (globalThis as { happyDOM?: { settings: Record<string, unknown> } }).happyDOM
if (happyDOM) {
    Object.assign(happyDOM.settings, {
        disableIframePageLoading: true,
        disableJavaScriptFileLoading: true,
        disableCSSFileLoading: true,
    })
}
