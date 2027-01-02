# livekit-client 2.26.3

LiveKit's library for browsers, which carries the browser client's calls. Both files are
unchanged from the [npm package](https://www.npmjs.com/package/livekit-client/v/2.26.3)
(integrity `sha512-KCSbg8+TLPjTMmGRs2orkpnqigpRheJO6l/gBmhjYDfUj6owe2uRi8T9eRUdKpen4uQ5u/Qb+9sZ8ckEvtJ39g==`),
apart from their names:

| Here | In the package |
|---|---|
| `livekit-client.js` | `dist/livekit-client.esm.mjs` |
| `livekit-client-e2ee-worker.js` | `dist/livekit-client.e2ee.worker.mjs` |

They end in `.js` because web servers don't all know `.mjs`, and browsers refuse a module
sent as the wrong type. Trunk puts them beside the page, which loads them when a call
starts. `livekit-client.LICENSE.txt` has the licences of the library (Apache 2.0) and of the
packages built into it, and is served with them.

`livekit-web/js/livekit.js` is the only code that uses the library. To update it, replace both
files and the licences, then run `scripts/qa_web_calls.py`.
