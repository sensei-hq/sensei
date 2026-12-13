# leftovers-closeout

No WebKit browser project belongs in a Tauri-socket harness: the
WebKit this app ships in (WKWebView) is exercised through the tauri
and cold modes, and a browser project would test a web build the
harness does not run. The ported catalog reviewers have no local
copies to delete; the repo-local agents are distinct, referenced and
live, and stay.
