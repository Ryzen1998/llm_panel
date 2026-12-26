import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Test only: runs the steps in LLM_PANEL_QT_STEPS (";"-separated), then any that come on stdin
// (one per line), and logs to stdout, for the screenshots and numbers taken on a private display.
// Does nothing without LLM_PANEL_QT_STEPS.
//   wait:MS  open:ROW|TITLE  send:TEXT  stop  waitreply  end  top  scrollup:MS:PX  frames  stats
//   shot:PATH  art:N  closeart  max  min  normal  size  log:TEXT  proxy  spin:1|0  quit
//   card:N (where artifact N's Open button is)  where (the artifact's page and its link button)
//   artlink:URL  artproblem:TEXT (the pane's two banners, as if its page had reported them)
//   branch:MSG:N (version N of a reply, from 0)  artbanners (what they say, and the version shown)  runagain  stoppage (its buttons)
//   choices (every Preview | Code and the like on screen, and which is lit)
//   garbled (words on screen that were read in the wrong encoding)
//   saved (what the artifact in the pane, and all on disk, have saved)
//   pagesave:PATH  pagefile:PATH (the answer to a page that saves or opens a file; "" cancels)
//   zoom[:in|out|full|fit|png|png-clear|svg] (the page's size, logged after)  composer (what it holds, logged)
//   openas:N (the reply's Nth code block that can, as an artifact)  compare:0|1|vN (Code's What changed, and with which)
//   focus (which item has the keyboard focus)  hover (where the pointer is, found without a click)
//   resize:WxH (not under the smallest size)  newchat  type:TEXT (composer text, not sent)
//   fold:1|0 (the sidebar)  code:N (artifact N's source)  wide:1|0 (the pane)  toast:TEXT (!TEXT an error, !!TEXT one that stays)
//   theme:NAME=VALUE (a Theme value, e.g. zoom=1.25)
//   stay:select (ten letters of the text with the focus)  stay:keep, then stay:same (the scroll places, the selected words and the composer's are what they were)
//   rect:TEXT[:N] (where the Nth button named TEXT is: a button's name is its text or tooltip)
//   codegap (the room between a title and its time in the Code screen's list)
//   submit:TEXT (typed and sent from the composer)  held (the message waiting for the reply)
//   palette:QUERY  pick:N (the palette's Nth entry)  find:TEXT  findnext  chatmenu  folders
//   listmenu:ROW  thinkmenu  remember:MSG  closeall  hot:MSG (the pointer on message MSG)
//   thought:MSG (its reasoning opened or closed)  folder:NAME (folded or unfolded)  pin
//   move:FOLDER (the chat in the window; "" takes it out)  attach:PATH  retry:MSG  rename:TITLE
//   startmodel  stopmodel  serverwait:STATE (until the server is in it, up to 30 s)  modelmenu
//   ctxmenu  ctx:TOKENS  profile:N  serverlog (the log, at its end)
//   settings:PAGE (Settings on a page; "" the last one)  settingsclose  settingsfind:WORDS
//   settingsscroll:PX  setting:NAME=JSON  sharenewkey[:yes] (its dialog)  copy:NAME (presses that Copy button, logs what's on the clipboard)  editprofile:N (-1 a new one)  editor:ACT[=VALUE] (the one open; see there)  editpreset:N
//   memorymode:0|1  addfact:TEXT
//   tools (the Tools menu)  toolspage:KEY (a tool's page)  tool:KEY=DIR (opens a tool: a stand-in)
//   running (logs what quitting would leave running)  close (the window's close: it may ask)
//   websearch:ACT (Settings > Code agent > Web search: key=TEXT, server=URL,USER,PASSWORD, dialog,
//   dropkey, dropserver, test, state)
//   quitchoice:cancel|leave|stop (the quit prompt's answer)
//   apps (logs Apps.list)  appsrefresh (reads them and their chats again)  appbutton (the pane's Install as app / Open app / Update app)
//   appclick (presses it)  installask:NAME (the install dialog open, with a name)
//   installgo:DESK:NET (0|1 each: ticked, then Install)  installopen (the dialog's Open it)
//   appsop:OP:ID[:ARG] (Apps.OP(ID[, ARG]): open, remove, updateFromChat, undoUpdate,
//   setInternet, setDesktop, showFolder)  offer:N (artifact N's update offer, logged)
//   offerclick:N:update|undo
//   mcp (Settings › MCP servers)  mcptab:installed|machine|catalog  mcpedit:NAME ("" a new one)
//   mcpfield:FIELD=TEXT (the editor's name, command, args)  mcpsave  mcpcheck:KEY (user:NAME,
//   project:NAME; "" the editor's)  mcpwait[:editor] (until no check runs, or the editor's, up to 30 s)  mcppaste:JSON (the
//   dialog, with it typed in)  mcppasteadd  mcpsearch:WORDS  mcpcatwait (until the catalog has
//   answered)  mcpinstall:N (the dialog for result N)  mcpvalue:N=TEXT (its Nth field)
//   mcpinstalladd  mcpon:NAME=1|0  mcpanswer:NAME=1|0  mcpremove:NAME  mcpstate (logs the lists)
//   setup (setup, from Settings)  glimmersetup (the same with Glimmer ticked)  setupchoose:PART=1|0 (qwen, glimmer, agent, opencode)
//   setupinstall (the button)  setupbegin (without its question about the disk)  setupwait:PHASE (up to 60 s)  setupfrac:PERCENT
//   (until the whole install is that far)  setupcancel  setupctx:TOKENS  setupfinish  setupremote (Use a model on another computer…)
//   setupclose  setupstate (logs what it shows)  agentinstall (the Code screen's button)
//   The Code screen: screen:chat|code  codeact:NAME[:JSON] (Code.act)  coderesume:N (the N-th session listed, or its title)  codetype:TEXT (the composer)
//   codesend:TEXT (typed, then Enter)  codewait:COND (up to 90 s, the terminal's 15 s: ready, idle, running, card,
//   approval, question, plan, review, noreview, project, down, mcpask, steps=N, alive=N,
//   text=WORDS: an agent's text row holds them; the terminal: term=WORDS (on its screen), termbusy,
//   termidle, termended)  termscreen (logs the terminal's screen)  clip:TEXT (copies it)  compose:PREEDIT|COMMIT
//   quitinfo (what the quit prompt lists of the agent's and the terminal's)  codestate (logs what it shows)  codepane:TAB
//   (changes, terminal, running; "" closes it)  codemenu:mode|think|more|rules|project
//   codescroll:MS:PX (the transcript, up)  codeend (its end, followed again)
//   runningpop (the status bar's Running popover)  codeall:allow|deny (answers every approval card
//   until the turn ends)  codeattach:PATH (a picture, as the paperclip's dialog gives it)
//   runningstop (the Running list's Stop all); codewait also takes none (nothing runs), failed=N (that many ended badly), pics=N
//   temp (a temporary chat)  savechat  chatstate (logs the chat's temporary, title, messages, listed,
//   instructions)  instructions (its dialog)  instructionstext:TEXT  instructionssave  preset:NAME
//   metermenu (the context meter's menu)  copylast (Ctrl+Shift+C)  compact
//   msgreply (Get a reply)  edit:MSG  unfocus (the keyboard on the messages, not the composer)
//   deletechat:TITLE  renamefolder:NAME  deletefolder:NAME  folderlist
//   editing (logs the composer: the message edited, its words and files)  msgfile:MSG:N (its Nth
//   file, large; -1 the composer's)  summary  foldermenu:NAME  views (logs which view is open)
//   zoom (logs the text size)  savepage:N:PATH (artifact N saved there)  outside (the pane's
//   question)  outsidego (its button)
//   drawn  codedrawn (what the last message is made of and where each part is drawn: drive.py's drawn)
//   atend (is the chat at its end)  place:keep  place:check (has what the view shows moved since)
// spin:1 keeps the window drawing every frame (a tiny spinner in the corner), so a frame that
// comes late is a real drop and not a frame there was nothing new to draw.
Item {
    id: t

    required property ApplicationWindow win
    required property Item chatList
    required property ListView chatView
    required property Loader artifactPane
    required property Item composer
    required property Item toast
    required property var commandPalette
    required property var findBar
    required property var chatMenu
    required property var thinkMenu
    required property var rememberDialog
    required property var switchDialog
    required property Item chatHeader
    required property Item sidebar
    required property var serverLog
    required property var settingsPage
    required property var setupPage
    required property var toolsMenu
    required property var quitPrompt
    required property var codePane
    required property var running
    required property var runningPop
    required property var statusBar
    property string stayed
    property var steps: []
    property int at: 0
    // what place:keep saw
    property var kept: null
    property bool firstFrame: false
    // when a step that waits for something began (0: none is waiting)
    property double waitingSince: 0

    function log(s) {
        Backend.log("qt: " + s);
    }

    // the first item under `item` with this objectName
    function named(item, name) {
        if (!item)
            return null;
        if (item.objectName === name)
            return item;
        for (let i = 0; i < item.children.length; i++) {
            const found = named(item.children[i], name);
            if (found)
                return found;
        }
        return null;
    }

    // every item under `item` with this objectName
    function all(item, name, out) {
        if (item && item.objectName === name)
            out.push(item);
        for (let i = 0; item && i < item.children.length; i++)
            all(item.children[i], name, out);
        return out;
    }

    // every button under `item` that is on screen and named `text`, in the order they are drawn
    function buttons(item, text, out) {
        if (!item || !item.visible)
            return out;
        if (item.width > 0 && (item.objectName === text || (item.text === text && typeof item.clicked === "function")))
            out.push(item);
        for (let i = 0; i < item.children.length; i++)
            buttons(item.children[i], text, out);
        return out;
    }

    // Settings' Copy button that is called `what` and in sight
    function copiers(item, what) {
        if (!item || !item.visible)
            return null;
        if (item.what === what)
            return item;
        for (const c of item.children) {
            const b = copiers(c, what);
            if (b)
                return b;
        }
        return null;
    }

    // "x,y,w,h" of an item in the window, or "none"
    function rect(item) {
        if (!item || !item.visible)
            return "none";
        const p = item.mapToItem(null, 0, 0);
        return Math.round(p.x) + "," + Math.round(p.y) + "," + Math.round(item.width) + "," + Math.round(item.height);
    }

    function next() {
        if (at >= steps.length)
            return;
        const s = steps[at++];
        const i = s.indexOf(":");
        const cmd = i < 0 ? s : s.slice(0, i);
        const arg = i < 0 ? "" : s.slice(i + 1);
        let wait = 1;
        switch (cmd) {
        case "wait":
            wait = parseInt(arg);
            break;
        case "open":
            {
                const row = /^\d+$/.test(arg) ? parseInt(arg) : t.win.chats.find(arg);
                t.chatList.select(row);
                log("opened " + row + " rows=" + t.chatView.count + " messages=" + t.win.messages.messages);
                break;
            }
        case "send":
            t.chatView.follow = true;
            t.win.messages.send(arg);
            break;
        case "stop":
            t.win.messages.stop();
            break;
        case "waitreply":
            if (t.win.messages.streaming) {
                at--;
                wait = 50;
            } else {
                log("reply " + t.win.messages.status);
            }
            break;
        case "end":
            t.chatView.follow = true;
            t.chatView.positionViewAtEnd();
            break;
        case "top":
            t.chatView.follow = false;
            t.chatView.positionViewAtBeginning();
            break;
        case "scrollup":
            {
                const [ms, px] = arg.split(":").map(Number);
                scroll.from = t.chatView.contentY;
                scroll.to = t.chatView.contentY - px;
                scroll.duration = ms;
                t.chatView.follow = false;
                scroll.start();
                break;
            }
        case "codescroll":
            {
                // the Code screen's transcript, PX up (negative: down) over MS
                const [ms, px] = arg.split(":").map(Number);
                const tr = t.win.code.transcript;
                codeScroll.from = tr.contentY;
                codeScroll.to = tr.contentY - px;
                codeScroll.duration = ms;
                tr.follow = false;
                codeScroll.start();
                break;
            }
        case "codeend":
            t.win.code.transcript.follow = true;
            t.win.code.transcript.positionViewAtEnd();
            break;
        case "codeatend":
            {
                // the last row's foot is in view
                const l = t.win.code.transcript;
                const under = Math.round(l.originY + l.contentHeight - l.contentY - l.height);
                log("code at its end " + (under <= 0) + ", " + under + " px under it, follow " + l.follow + ", height " + Math.round(l.height));
            }
            break;
        case "atend":
            {
                const l = t.chatView;
                const under = Math.round(l.originY + l.contentHeight - l.contentY - l.height);
                log("chat at its end " + (under <= 0) + ", " + under + " px under it, follow " + l.follow);
                break;
            }
        case "place":
            {
                // the topmost row that's wholly in view, and where it is
                const l = t.chatView;
                if (arg === "keep") {
                    let r = l.indexAt(l.width / 2, l.contentY) + 1;
                    kept = {"row": r, "y": l.itemAtIndex(r).y - l.contentY};
                    log("place row " + r + " at " + Math.round(kept.y));
                } else {
                    const it = l.itemAtIndex(kept.row);
                    log("place moved " + (it ? Math.round(it.y - l.contentY - kept.y) : "away") + ".");
                }
                break;
            }
        case "drawn":
            {
                const m = t.win.messages;
                const parts = [];
                for (let r = m.firstRow(m.lastReply()); r < t.chatView.count; r++)
                    parts.push(m.data(m.index(r, 0), 256) + ":" + rect(named(t.chatView.itemAtIndex(r), "words")));
                log("drawn view:" + rect(t.chatView) + " " + parts.join(" "));
                break;
            }
        case "codedrawn":
            {
                const l = t.win.code.transcript;
                // the last row with words (a turn's end is a row too)
                let r = l.count - 1;
                while (r > 0 && l.model.data(l.model.index(r, 0), 256) !== "text")
                    r--;
                const kinds = JSON.parse(l.model.data(l.model.index(r, 0), 261) || "[]").map(b => b.k || "text");
                const items = all(l.itemAtIndex(r), "words", []);
                log("drawn view:" + rect(l) + " " + kinds.map((k, i) => k + ":" + rect(items[i])).join(" "));
                break;
            }
        case "frames":
            Tools.resetFrames();
            break;
        case "stay":
            {
                const item = t.win.activeFocusItem;
                if (arg === "select") {
                    item.select(5, 15);
                    break;
                }
                const code = t.win.screen === "code";
                const now = JSON.stringify({
                    "chat": code ? 0 : Math.round(t.chatView.contentY),
                    "code": code ? Math.round(t.win.code.transcript.contentY) : 0,
                    "selected": item && item.selectedText !== undefined ? item.selectedText : null,
                    "from": item && item.selectionStart !== undefined ? item.selectionStart : -1
                });
                if (arg === "keep")
                    stayed = now;
                log("stay " + (arg === "keep" ? "kept " : now === stayed ? "same " : "CHANGED from " + stayed + " to ") + now + " " + Theme.key);
                break;
            }
        case "stats":
            log("frames " + Tools.frameStats() + " | " + t.win.messages.renderStats());
            break;
        case "shot":
            log("shot " + arg + " " + Tools.grab(t.win, arg));
            break;
        case "art":
            t.win.openArtifact(t.win.messages.artifactRow(parseInt(arg)));
            log("artifact " + (t.win.artifact ? t.win.artifact.kind + " " + t.win.artifact.url : "none"));
            break;
        case "card":
            {
                const row = t.win.messages.artifactRow(parseInt(arg));
                t.chatView.follow = false;
                t.chatView.positionViewAtIndex(row, ListView.Center);
                log("card " + arg + " " + rect(named(t.chatView.itemAtIndex(row), "open")));
                break;
            }
        case "rect":
            {
                const cut = arg.lastIndexOf(":");
                const nth = cut < 0 ? NaN : parseInt(arg.slice(cut + 1));
                const name = isNaN(nth) ? arg : arg.slice(0, cut);
                // the window, then its menus and dialogs
                const found = buttons(Overlay.overlay, name, buttons(t.win.contentItem, name, []));
                log("rect " + rect(found[isNaN(nth) ? 0 : nth]) + " of " + found.length);
                break;
            }
        case "where":
            log("where web " + rect(named(t.artifactPane.item, "artifactWeb")) + " link " + rect(named(t.artifactPane.item, "openLink")));
            break;
        case "hover":
            log("hover " + Math.round(hover.point.position.x) + "," + Math.round(hover.point.position.y) + " size " + t.win.width + "x" + t.win.height);
            break;
        case "focus":
            log("focus active=" + t.win.active + " item=" + t.win.activeFocusItem + " in=" + ([["settings", t.settingsPage], ["setup", t.setupPage], ["sidebar", t.sidebar]].filter(p => t.win.inside(t.win.activeFocusItem, p[1])).map(p => p[0])[0] || "none") + " settings=" + t.settingsPage.visible);
            break;
        case "artlink":
            // the banner a page's link asks for, as if the page had reported it
            t.artifactPane.item.link = arg;
            break;
        case "artproblem":
            t.artifactPane.item.problem = arg;
            break;
        case "saved":
            log("saved pane=" + (t.artifactPane.item ? t.artifactPane.item.saves.has : "-") + " disk=" + Backend.savedData());
            break;
        case "garbled":
            {
                // words on screen that were read in the wrong encoding (`Â·` for `·`)
                const bad = [];
                const go = item => {
                    if (!item || !item.visible)
                        return;
                    if (typeof item.text === "string" && /[\u00c2\u00c3][\u0080-\u00bf\u20ac]|\u00e2[\u0080\u20ac\u2020]|\ufffd/.test(item.text))
                        bad.push(item.text.slice(0, 60));
                    for (const c of item.children)
                        go(c);
                };
                go(t.win.contentItem);
                go(Overlay.overlay);
                log("garbled " + bad.length + " " + JSON.stringify(bad));
                break;
            }
        case "choices":
            {
                // each row of choices on screen, and the one that is drawn as picked
                const seen = [];
                const go = item => {
                    if (!item || !item.visible)
                        return;
                    if (item.options !== undefined && typeof item.picked === "function") {
                        const segs = [];
                        const lit = i => {
                            if (i.objectName.startsWith("choice-"))
                                segs.push(i);
                            for (const c of i.children)
                                lit(c);
                        };
                        lit(item);
                        seen.push("choice " + segs.map(x => x.modelData).join(",") + " lit=" + segs.filter(x => x.on).map(x => x.index).join());
                        return;
                    }
                    for (const c of item.children)
                        go(c);
                };
                go(t.win.contentItem);
                go(Overlay.overlay);
                log("choices " + seen.join(" | "));
                break;
            }
        case "artbanners":
            {
                const a = t.artifactPane.item;
                log("banners problem=" + a.problem + " | absent=" + a.absent.length + " " + (a.problem === "" ? a.absentWords : "(waits)") + " | note=" + a.note + " | link=" + a.link + " | stuck=" + a.pageAsks.stuck + " | version=" + (a.gone ? "gone" : a.current ? a.current.version : "-") + "/" + a.versions.length + " row=" + a.artifact.row + " | whole=" + a.pageAsks.wholeScreen + " vis=" + t.win.visibility);
                break;
            }
        case "branch":
            {
                const [m, by] = arg.split(":").map(Number);
                t.win.messages.switchBranch(m, by);
                break;
            }
        case "runagain":
            named(t.artifactPane.item, "runAgain").clicked();
            break;
        case "stoppage":
            named(t.artifactPane.item, "stopPage").clicked();
            break;
        case "zoom":
            {
                const z = t.artifactPane.item.pageZoom;
                if (arg.startsWith("png") || arg === "svg")
                    z.exportAs(arg);
                else if (arg !== "")
                    z.go(arg);
                log("zoom " + z.percent + " " + z.mode + " drawing=" + z.drawing + " usable=" + z.usable + " keys=" + z.keys);
                break;
            }
        case "composer":
            log("composer " + JSON.stringify(t.composer.text) + " focus=" + t.win.inside(t.win.activeFocusItem, t.composer) + " wide=" + t.win.paneWide);
            break;
        case "openas":
            {
                const m = t.win.messages, all = [];
                for (let i = 0; i < t.chatView.count; i++) {
                    const a = m.artifact(i);
                    if (a !== "" && JSON.parse(a).block)
                        all.push(i);
                }
                if (parseInt(arg) < all.length)
                    t.win.openArtifact(all[parseInt(arg)]);
                const a = t.win.artifact;
                log("openas " + all.length + (a ? " " + a.kind + " " + a.id + " v" + a.version + "/" + a.versions : ""));
                break;
            }
        case "compare":
            {
                const c = t.artifactPane.item.compare;
                if (arg.startsWith("v"))
                    c.picked = parseInt(arg.slice(1));
                else if (arg !== "")
                    c.wanted = arg === "1";
                log("compare on=" + c.on + (c.other ? " v" + c.older.version + " to v" + c.newer.version : "") + (c.diff ? " +" + c.diff.added + " -" + c.diff.removed + " lines=" + c.diff.lines.length : ""));
                break;
            }
        case "pagesave":
            t.artifactPane.item.pageAsks.saveFile(arg);
            break;
        case "pagefile":
            t.artifactPane.item.pageAsks.answerFile(arg === "" ? [] : [arg]);
            break;
        case "closeart":
            t.win.artifact = null;
            break;
        case "resize":
            {
                // never under the window's smallest size: a user can't drag it there either
                const [w, h] = arg.split("x").map(Number);
                t.win.width = Math.max(w, t.win.minimumWidth);
                t.win.height = Math.max(h, t.win.minimumHeight);
                break;
            }
        case "newchat":
            t.win.newChat();
            break;
        case "type":
            t.composer.text = arg.replace(/\\n/g, "\n");
            t.composer.focusInput();
            break;
        case "fold":
            t.win.sidebarFolded = arg === "1";
            break;
        case "code":
            t.win.openArtifact(t.win.messages.artifactRow(parseInt(arg)), true);
            break;
        case "wide":
            t.win.paneWide = arg === "1";
            break;
        case "toast":
            // "!" first: an error; "!!": one that stays until it is closed
            t.toast.show(arg.replace(/^!+/, ""), arg.startsWith("!"), arg.startsWith("!!"));
            break;
        case "toasts":
            log("toast " + t.toast.text + " | status " + t.statusBar.status);
            break;
        case "theme":
            {
                const eq = arg.indexOf("=");
                const value = arg.slice(eq + 1);
                Theme[arg.slice(0, eq)] = isNaN(Number(value)) ? value : Number(value);
                break;
            }
        case "max":
            t.win.showMaximized();
            break;
        case "min":
            t.win.showMinimized();
            break;
        case "normal":
            t.win.showNormal();
            break;
        case "size":
            log("size " + t.win.width + "x" + t.win.height + " visibility=" + t.win.visibility);
            break;
        case "log":
            log(arg);
            break;
        case "spin":
            spinner.visible = arg === "1";
            break;
        case "proxy":
            log("proxy-hits " + Backend.proxyHits());
            break;
        case "submit":
            t.composer.text = arg;
            t.composer.submit();
            break;
        case "held":
            log("held " + JSON.stringify(t.win.messages.held));
            break;
        case "palette":
            t.commandPalette.show();
            t.commandPalette.type(arg);
            wait = 400;
            break;
        case "pick":
            t.commandPalette.pick(parseInt(arg));
            wait = 300;
            break;
        case "find":
            t.findBar.show();
            t.findBar.type(arg);
            log("find " + t.findBar.rows.length + " at " + t.findBar.at + " row " + t.chatView.findRow);
            break;
        case "findnext":
            t.findBar.step(1);
            log("find at " + t.findBar.at + " row " + t.chatView.findRow);
            break;
        case "chatmenu":
            t.win.chatMenuAt(true);
            break;
        case "folders":
            t.chatMenu.page = "folders";
            break;
        case "listmenu":
            {
                const row = parseInt(arg);
                t.chatList.menuRequested(t.win.chats.chatId(row), t.chatList, Math.round(120 * Theme.zoom), Math.round((row + 1.5) * Theme.rowHeight));
                break;
            }
        case "thinkmenu":
            t.thinkMenu.openUnder(t.composer.thinkChip);
            break;
        case "remember":
            t.win.remember(parseInt(arg));
            break;
        case "closeall":
            t.chatMenu.close();
            t.win.closeViews();
            t.thinkMenu.close();
            t.sidebar.modelMenu.close();
            t.sidebar.contextMenu.close();
            t.serverLog.close();
            t.settingsPage.modelSheet.editor.close();
            t.settingsPage.modelSheet.contextMenu.close();
            t.settingsPage.chatSheet.presetEditor.close();
            t.toolsMenu.close();
            t.quitPrompt.close();
            t.settingsPage.modelSheet.newKey.close();
            t.commandPalette.close();
            t.rememberDialog.close();
            t.switchDialog.close();
            t.findBar.hide();
            t.settingsPage.mcp.editor.close();
            t.settingsPage.mcp.paste.close();
            t.settingsPage.mcp.installer.close();
            t.win.code.modeMenu.close();
            t.win.code.modelMenu.close();
            t.win.code.thinkMenu.close();
            t.win.code.moreMenu.close();
            t.win.code.rulesMenu.close();
            t.sidebar.codeSide.projectMenu.close();
            t.runningPop.close();
            break;
        case "hot":
            t.chatView.hoveredMsg = parseInt(arg);
            break;
        case "thought":
            t.chatView.toggleThought(parseInt(arg), false);
            break;
        case "folder":
            t.win.chats.toggleFolder(arg);
            break;
        case "pin":
            t.win.chats.togglePin(t.win.messages.chatId);
            break;
        case "move":
            t.win.chats.moveToFolder(t.win.messages.chatId, arg);
            break;
        case "attach":
            t.win.messages.attach(arg);
            break;
        case "retry":
            t.chatView.follow = true;
            t.win.messages.retry(parseInt(arg));
            break;
        case "rename":
            t.win.chats.rename(t.win.messages.chatId, arg);
            break;
        case "startmodel":
            Backend.startModel();
            break;
        case "stopmodel":
            Backend.stopModel();
            break;
        case "serverwait":
            if (Backend.serverState !== arg && Date.now() - (waitingSince || Date.now()) < 30000) {
                if (!waitingSince)
                    waitingSince = Date.now();
                at--;
                wait = 100;
                break;
            }
            log("server " + Backend.serverState + (Backend.serverState === arg ? "" : " (waited for " + arg + ")") + " after " + Math.round((Date.now() - (waitingSince || Date.now())) / 100) / 10 + " s");
            waitingSince = 0;
            break;
        case "modelmenu":
            t.sidebar.openModelMenu();
            break;
        case "ctxmenu":
            t.sidebar.contextMenu.openUnder(t.sidebar.modelCard.contextItem);
            break;
        // glimmerpreset:KEY  Glimmer's ("auto" for Automatic); switch:yes|no  the question before a change of models
        case "glimmerpreset":
            Backend.setPreset(arg === "auto" ? "" : arg);
            break;
        case "switch":
            log("switch " + (t.switchDialog.visible ? t.switchDialog.title + " " + t.switchDialog.text : "not asked"));
            if (arg === "yes")
                t.switchDialog.accept();
            else if (arg === "no")
                t.switchDialog.close();
            break;
        case "ctx":
            Backend.setContext(parseInt(arg));
            break;
        // manymodels:N  so many more profiles, with long names, elsewhere (nothing answers there)
        case "manymodels": {
            const seen = Backend.profileList();
            const d = JSON.parse(seen);
            const list = d.profiles;
            for (let i = 1; i <= parseInt(arg); i++)
                list.push(Object.assign({}, list[list.length - 1], {
                    "name": i % 3 === 0 ? "Model " + i : "Qwen4 235B-A22B Thinking 2607 Unbound NVFP4 long context, build " + i,
                    "base_url": "http://127.0.0.1:9/v1"
                }));
            Backend.saveProfiles(JSON.stringify(list), d.active, seen);
            wait = 300;
            break;
        }
        // calm:1  as if the system asked for less motion
        case "calm":
            t.win.calm = arg === "1";
            break;
        case "profile":
            Backend.selectProfile(parseInt(arg));
            break;
        case "serverlog":
            t.serverLog.show();
            break;
        case "settings":
            t.win.openSettings(arg);
            break;
        case "apps":
            log("apps " + Apps.list);
            break;
        case "appsrefresh":
            Apps.refresh();
            break;
        case "appbutton":
            {
                const b = t.artifactPane.item ? t.artifactPane.item.installButton : null;
                log("appbutton " + (b && b.visible ? b.text + " installed=" + b.installed + " app=v" + b.appVersion + " shown=v" + b.shownVersion : "none"));
                break;
            }
        case "appclick":
            t.artifactPane.item.installButton.clicked();
            break;
        case "installask":
            {
                const d = t.artifactPane.item.installDialog;
                t.artifactPane.item.installButton.clicked();
                d.name = arg;
                log("install dialog " + d.opened + " name=" + d.name);
                break;
            }
        case "installgo":
            {
                const d = t.artifactPane.item.installDialog;
                const [desk, net] = arg.split(":");
                d.desktop = desk === "1";
                d.internet = net === "1";
                d.submit();
                break;
            }
        case "installopen":
            t.artifactPane.item.installDialog.submit();
            break;
        case "appsop":
            {
                const [op, id, a] = arg.split(":");
                if (a === undefined)
                    Apps[op](id);
                else
                    Apps[op](id, a === "1" || a === "true");
                log("appsop " + op + " " + id);
                break;
            }
        case "offer":
        case "offerclick":
            {
                const [n, what] = arg.split(":");
                const row = t.win.messages.artifactRow(parseInt(n));
                t.chatView.follow = false;
                t.chatView.positionViewAtIndex(row, ListView.Center);
                const o = named(t.chatView.itemAtIndex(row), "appOffer");
                if (cmd === "offer")
                    log("offer " + n + " " + (o && o.visible ? o.phase + " " + o.appName + " v" + o.appVersion + "->v" + o.version : "none"));
                else if (o && what === "undo")
                    o.undo();
                else if (o)
                    o.update();
                break;
            }
        case "codetab":
            t.settingsPage.codeSheet.tab = arg;
            break;
        case "websearch":
            {
                // websearch:key=TEXT | server=URL,USER,PASSWORD | dialog | dropkey | dropserver | test | state
                const c = t.settingsPage.codeSheet;
                const act = arg.split("=")[0];
                const what = arg.slice(act.length + 1);
                if (JSON.parse(c.prefsObj.search).busy !== "") {
                    at--;
                    wait = 100;
                    break;
                }
                if (act === "key") {
                    c.keyInput.text = what;
                    c.saveKey();
                } else if (act === "dialog") {
                    c.searchDialog.edit(c.web.server);
                } else if (act === "server") {
                    const parts = what.split(",");
                    if (!c.searchDialog.opened)
                        c.searchDialog.edit(c.web.server);
                    c.searchDialog.fill(parts[0], parts[1] || "", parts[2] || "");
                } else if (act === "dropkey") {
                    c.prefsObj.saveSearchKey("");
                } else if (act === "dropserver") {
                    c.prefsObj.saveSearchServer("", "", "remove", "");
                } else if (act === "test") {
                    c.prefsObj.testSearchServer();
                } else {
                    log("websearch " + c.prefsObj.search);
                }
                wait = 200;
            }
            break;
        case "agentprefs":
            {
                const p = t.settingsPage.codeSheet.prefsObj;
                log("agentprefs " + p.phase + " " + JSON.parse(p.rows).length + " rows " + p.failure);
            }
            break;
        case "agentsave":
            {
                // agentsave:SECTION:KEY:JSON
                const parts = arg.split(":");
                t.settingsPage.codeSheet.prefsObj.save(parts[0], parts[1], parts.slice(2).join(":"));
            }
            break;
        case "settingsclose":
            t.win.closeSettings();
            break;
        case "settingsfind":
            t.settingsPage.search.text = arg;
            break;
        case "settingsscroll":
            t.settingsPage.flick.contentY = parseInt(arg);
            break;
        case "setting":
            Backend.setSetting(arg.slice(0, arg.indexOf("=")), arg.slice(arg.indexOf("=") + 1));
            break;
        case "copy": {
            const b = t.copiers(t.settingsPage, arg);
            if (b)
                b.clicked();
            paster.clear();
            paster.paste();
            log("copied " + (b ? paster.text : "nothing: no such button"));
            break;
        }
        case "sharenewkey":
            if (arg === "yes")
                t.settingsPage.modelSheet.newKey.accept();
            else
                t.settingsPage.modelSheet.newKey.ask();
            break;
        case "editprofile":
            t.settingsPage.modelSheet.editor.edit(parseInt(arg));
            break;
        case "editor":
            {
                // the profile editor open now: remote, vendor=KEY, key=TEXT, model=ID, name=TEXT, replace, drop, list,
                // check, menu, save, wait (for a company's answer), state
                const e = t.settingsPage.modelSheet.editor;
                if (arg === "wait" && e.asking !== "") {
                    at--;
                    wait = 100;
                    break;
                }
                e.step(arg.indexOf("=") < 0 ? arg : arg.slice(0, arg.indexOf("=")), arg.indexOf("=") < 0 ? "" : arg.slice(arg.indexOf("=") + 1));
                if (arg === "state")
                    log("editor " + JSON.stringify(e.told()));
                wait = 200;
                break;
            }
        case "editpreset":
            t.settingsPage.chatSheet.presetEditor.edit(t.settingsPage.chatSheet.presets, parseInt(arg));
            break;
        case "memorymode":
            if (arg === "1")
                t.settingsPage.memorySheet.openText();
            else
                t.settingsPage.memorySheet.mode = 0;
            break;
        case "savememory":
            t.settingsPage.memorySheet.saveText();
            break;
        case "addfact":
            if (t.settingsPage.memorySheet.change("add", -1, arg))
                t.settingsPage.memorySheet.added = t.settingsPage.memorySheet.added.concat([arg]);
            break;
        case "tools":
            t.toolsMenu.prepare();
            t.toolsMenu.openOver(t.sidebar.toolsButton);
            break;
        case "toolspage":
            t.toolsMenu.page = arg;
            break;
        case "tool":
            Backend.openTool(arg.slice(0, arg.indexOf("=")), arg.slice(arg.indexOf("=") + 1));
            break;
        case "running":
            log("running: " + Backend.running());
            break;
        case "close":
            log("close");
            t.win.close();
            break;
        case "quitchoice":
            log("quit prompt: " + arg);
            t.quitPrompt.answer(arg);
            break;
        case "mcp":
            t.win.openSettings("mcp");
            t.settingsPage.pick("mcp");
            break;
        case "mcptab":
            t.settingsPage.mcp.pick(arg);
            break;
        case "mcpedit":
            t.settingsPage.mcp.edit(arg);
            break;
        case "mcpfield":
            {
                const name = arg.slice(0, arg.indexOf("="));
                const f = named(t.settingsPage.mcp.editor.contentItem, "mcp-edit-" + name);
                if (f) {
                    f.text = arg.slice(arg.indexOf("=") + 1);
                    t.settingsPage.mcp.editor.edited();
                }
                log("mcpfield " + name + (f ? "" : " not found"));
                break;
            }
        case "mcpsave":
            t.settingsPage.mcp.editor.save();
            log("mcpsave " + (t.settingsPage.mcp.editor.opened ? "kept open: " + t.settingsPage.mcp.editor.problem + t.settingsPage.mcp.editor.failure : "saved"));
            break;
        case "mcpcheck":
            if (arg === "")
                Mcp.checkDraft(t.settingsPage.mcp.editor.fields());
            else
                Mcp.check(arg);
            break;
        case "mcpwait":
            if (((arg !== "editor" && Mcp.installed.indexOf("\"running\"") >= 0) || Mcp.draftCheck.indexOf("\"running\"") >= 0) && Date.now() - (waitingSince || Date.now()) < 30000) {
                if (!waitingSince)
                    waitingSince = Date.now();
                at--;
                wait = 100;
                break;
            }
            waitingSince = 0;
            log("mcp checks done");
            break;
        case "mcppaste":
            t.settingsPage.mcp.paste.ask();
            t.settingsPage.mcp.paste.text = arg;
            wait = 300;
            break;
        case "mcppasteadd":
            t.settingsPage.mcp.paste.add();
            break;
        case "mcpsearch":
            t.settingsPage.mcp.searchField.text = arg;
            Mcp.search(arg, false);
            break;
        case "mcpcatwait":
            if (Mcp.catalog.indexOf("\"loading\":true") >= 0 && Date.now() - (waitingSince || Date.now()) < 30000) {
                if (!waitingSince)
                    waitingSince = Date.now();
                at--;
                wait = 100;
                break;
            }
            waitingSince = 0;
            log("mcp catalog " + JSON.parse(Mcp.catalog).results.length + " results");
            break;
        case "mcpinstall":
            t.settingsPage.mcp.installer.ask(parseInt(arg));
            break;
        case "mcpvalue":
            {
                const d = t.settingsPage.mcp.installer;
                const n = parseInt(arg.slice(0, arg.indexOf("=")));
                const f = d.fields[n];
                if (f) {
                    d.values[f.key] = arg.slice(arg.indexOf("=") + 1);
                    d.refresh();
                    // the field shows it too
                    const col = d.contentItem;
                    const all = [];
                    const walk = it => {
                        if (it.echoMode !== undefined && it.placeholderText !== undefined && it.visible)
                            all.push(it);
                        for (let i = 0; i < it.children.length; i++)
                            walk(it.children[i]);
                    };
                    walk(col);
                    if (all[n])
                        all[n].text = d.values[f.key];
                }
                log("mcpvalue " + (f ? f.label : "none"));
                break;
            }
        case "mcpinstalladd":
            t.settingsPage.mcp.installer.install();
            log("mcpinstall " + (t.settingsPage.mcp.installer.opened ? "kept open: " + t.settingsPage.mcp.installer.failure : "added"));
            break;
        case "mcpon":
            Mcp.setOn(arg.slice(0, arg.indexOf("=")), arg.endsWith("=1"));
            break;
        case "mcpanswer":
            Mcp.setAnswer(arg.slice(0, arg.indexOf("=")), arg.endsWith("=1"));
            break;
        case "mcpremove":
            Mcp.remove(arg);
            break;
        case "mcpstate":
            log("mcp installed " + Mcp.installed);
            log("mcp machine " + Mcp.machine);
            break;
        case "setup":
            t.win.openSetup(false);
            break;
        case "glimmersetup":
            t.win.openSetup(false, "glimmer");
            break;
        case "setupinstall":
            // as the button does it: a full disk is asked about first
            t.setupPage.install();
            log("setup phase " + t.setupPage.phase + " asked " + t.setupPage.asking);
            break;
        case "setupbegin":
            Setup.begin();
            break;
        case "setupwait":
            if (t.setupPage.phase !== arg && Date.now() - (waitingSince || Date.now()) < 60000) {
                if (!waitingSince)
                    waitingSince = Date.now();
                at--;
                wait = 100;
                break;
            }
            log("setup " + t.setupPage.phase + (t.setupPage.phase === arg ? "" : " (waited for " + arg + ")"));
            waitingSince = 0;
            break;
        case "setupfrac":
            {
                // until the whole install has come this far (percent), up to 60 s
                const f = JSON.parse(Setup.view).frac || 0;
                if (f * 100 < parseInt(arg) && t.setupPage.phase === "running" && Date.now() - (waitingSince || Date.now()) < 60000) {
                    if (!waitingSince)
                        waitingSince = Date.now();
                    at--;
                    wait = 50;
                    break;
                }
                log("setup at " + Math.round(f * 100) + " %");
                waitingSince = 0;
                break;
            }
        case "setupcancel":
            Setup.cancel();
            break;
        case "setupctx":
            Setup.setContext(parseInt(arg));
            break;
        case "setupchoose":
            // PART=1 or PART=0
            Setup.choose(arg.split("=")[0], arg.endsWith("=1"));
            break;
        case "agentinstall":
            Setup.installAgent();
            break;
        case "setupfinish":
            t.setupPage.closed();
            log("setup finished, shown=" + t.setupPage.visible);
            break;
        case "setupremote":
            t.setupPage.remoteAsked();
            break;
        case "setupclose":
            t.win.closeSetup();
            break;
        case "setupstate":
            log("setup view " + Setup.view);
            break;
        case "quit":
            log("quit");
            Tools.quit(0);
            return;
        case "screen":
            t.win.showScreen(arg);
            wait = 200;
            break;
        case "codeact":
            {
                const c = arg.indexOf(":");
                const args = c < 0 ? {} : JSON.parse(arg.slice(c + 1));
                // a card's answer without its index: the card shown
                if (args.i === undefined && t.win.code.st.card)
                    args.i = t.win.code.st.card.i;
                t.win.code.act(c < 0 ? arg : arg.slice(0, c), args);
                wait = 100;
                break;
            }
        case "coderesume":
            {
                // the N-th session in the sidebar's list (0: the newest), or the one with this title
                const list = t.win.code.st.sessions || [];
                const n = /^\d+$/.test(arg) ? parseInt(arg) : list.findIndex(x => x.title === arg);
                log("coderesume " + (list[n] ? list[n].id + " " + list[n].title : "none"));
                if (list[n])
                    t.win.code.act("resume", {"id": list[n].id});
                wait = 100;
                break;
            }
        case "codetype":
            t.win.code.composer.text = arg;
            break;
        case "codesend":
            t.win.code.composer.text = arg;
            t.win.code.composer.submit();
            wait = 100;
            break;
        case "codewait":
            {
                const st = t.win.code.st;
                const items = t.win.code.transcript;
                let ok = false;
                const eq = arg.indexOf("=");
                const what = eq < 0 ? arg : arg.slice(0, eq);
                const val = eq < 0 ? "" : arg.slice(eq + 1);
                switch (what) {
                case "ready":
                    ok = !!st.server && !st.loading && st.canSend === true;
                    break;
                case "idle":
                    ok = !st.running && !st.card;
                    break;
                case "sent":
                    // (nothing waits in the composer, and the task it began has ended)
                    ok = st.waits === "" && t.win.code.composer.text === "" && !st.running && !st.card;
                    break;
                case "running":
                    ok = st.running === true;
                    break;
                case "helpers":
                    // (N subagents at work with no turn on)
                    ok = !st.running && st.helpers === parseInt(val);
                    break;
                case "sum":
                    ok = (st.summingAt || 0) > 0;
                    break;
                case "nosum":
                    ok = !st.summingAt && st.compacting !== true;
                    break;
                case "card":
                    ok = !!st.card;
                    break;
                case "approval":
                case "question":
                case "plan":
                    ok = !!st.card && st.card.kind === what;
                    break;
                case "review":
                    ok = !!st.review && st.review.rows.length > 0;
                    break;
                case "noreview":
                    ok = !st.review || st.review.rows.length === 0;
                    break;
                case "project":
                    ok = !!st.project;
                    break;
                case "down":
                    ok = !!st.down;
                    break;
                case "mcpask":
                    ok = !!st.mcpAsk;
                    break;
                case "steps":
                    ok = items.count >= parseInt(val);
                    break;
                case "term":
                    // the terminal's screen holds the words
                    ok = !!st.term && (st.term.screen || "").indexOf(val) >= 0;
                    break;
                case "termbusy":
                    ok = !!st.term && st.term.busy;
                    break;
                case "termidle":
                    ok = !!st.term && !st.term.busy;
                    break;
                case "termended":
                    ok = !!st.term && !!st.term.ended;
                    break;
                case "alive":
                    ok = t.running.alive >= parseInt(val);
                    break;
                case "none":
                    ok = t.running.alive === 0;
                    break;
                case "failed":
                    ok = t.running.failed >= parseInt(val);
                    break;
                case "server":
                    ok = Backend.serverState === val || Backend.sideState === val;
                    break;
                case "waits":
                    ok = !!st.card && !!st.card.with && st.card.with.waits === (val !== "no");
                    break;
                case "need":
                    ok = !!st.models && st.models.need === val;
                    break;
                case "pics":
                    ok = (st.pics || []).length >= parseInt(val) && !(st.picsOnWay > 0);
                    break;
                case "text":
                    for (let r = 0; r < items.count && !ok; r++) {
                        const it = items.itemAtIndex(r);
                        if (it && it.row && (it.row.indexOf(val) >= 0 || it.text.indexOf(val) >= 0))
                            ok = true;
                    }
                    if (!ok)
                        ok = Code.state.indexOf(val) >= 0;
                    break;
                default:
                    log("codewait: unknown " + arg);
                    ok = true;
                }
                if (!ok && Date.now() - (waitingSince || Date.now()) < (what.startsWith("term") ? 15000 : 90000)) {
                    if (!waitingSince)
                        waitingSince = Date.now();
                    at--;
                    wait = 100;
                    break;
                }
                log("codewait " + arg + (ok ? " ok" : " TIMED OUT") + " after " + (waitingSince ? Date.now() - waitingSince : 0) + " ms");
                waitingSince = 0;
                break;
            }
        case "codeall":
            {
                // answers each approval card with ARG (allow, deny) until the turn ends, up to 90 s
                const st = t.win.code.st;
                if (st.card && st.card.kind === "approval")
                    t.win.code.act(arg, {"i": st.card.i});
                if ((st.running || st.card) && Date.now() - (waitingSince || Date.now()) < 90000) {
                    if (!waitingSince)
                        waitingSince = Date.now();
                    at--;
                    wait = 150;
                    break;
                }
                log("codeall " + arg + (st.running ? " TIMED OUT" : " ok"));
                waitingSince = 0;
                break;
            }
        case "codeattach":
            Code.attach("file://" + arg);
            wait = 100;
            break;
        case "dshstate":
            log("dsh " + t.codePane.procs.dsh + " alive " + t.running.alive);
            break;
        case "runningleftover":
            log("leftover " + t.codePane.procs.leftoverNote);
            t.codePane.procs.stopLeftover();
            break;
        case "runningstop":
            t.codePane.procs.stopAll();
            wait = 100;
            break;
        case "codefocus":
            t.win.code.composer.focusInput();
            break;
        case "compose":
            {
                // the terminal's input method: PREEDIT|COMMIT
                const v = buttons(t.win.contentItem, "code-term", [])[0];
                if (v)
                    v.compose(arg.split("|")[0], arg.split("|")[1] || "");
                break;
            }
        case "quitinfo":
            log("quitinfo " + Code.quitInfo());
            break;
        case "codesendtype":
            // TEXT|MORE: MORE is typed before the engine has said a word about TEXT
            t.win.code.composer.text = arg.split("|")[0];
            t.win.code.composer.submit();
            t.win.code.composer.text += arg.split("|")[1];
            break;
        case "panestate":
            log("pane " + (t.win.codePane ? t.codePane.tab : "closed") + " files " + t.win.code.toReview + " keys " + (t.win.code.composer.field.activeFocus ? "composer" : "elsewhere"));
            break;
        case "codegap":
            {
                // the least room between a session's title and its time in the Code screen's list
                const titles = buttons(t.win.contentItem, "session-title", []);
                const whens = buttons(t.win.contentItem, "session-when", []);
                let least = 1e6;
                let cut = 0;
                for (const n of titles) {
                    const w = whens.find(x => x.parent === n.parent);
                    if (!w)
                        continue;
                    const end = n.mapToItem(null, Math.min(n.width, n.contentWidth), 0).x;
                    least = Math.min(least, w.mapToItem(null, 0, 0).x - end);
                    cut += n.truncated ? 1 : 0;
                }
                log("codegap " + (titles.length > 0 && least >= 6 ? "ok" : "TOUCHES") + " " + least.toFixed(1) + " cut " + cut + " of " + titles.length);
                break;
            }
        case "codebox":
            {
                // the composer's words, what they wait for, the user's messages in the transcript
                // and the last toast
                const tr = t.win.code.transcript;
                const sent = [];
                for (let r = 0; r < tr.count; r++) {
                    const it = tr.itemAtIndex(r);
                    if (it && it.kind === "user")
                        sent.push(it.text);
                }
                log("codebox " + JSON.stringify([t.win.code.composer.text, t.win.code.st.waits, sent, t.toast.last]));
                break;
            }
        case "codestate":
            {
                const st = t.win.code.st;
                // the transcript's red notes ("Couldn't set the sandbox: …")
                const errors = [];
                const tr = t.win.code.transcript;
                for (let r = 0; r < tr.count; r++) {
                    const it = tr.itemAtIndex(r);
                    if (it && it.row && it.row.indexOf('"tone":"err"') >= 0) {
                        if (it.kind === "note")
                            errors.push(it.text);
                    }
                }
                // the steps' background lines ("in background", "stopped with the agent")
                const bg = [];
                for (let r = 0; r < tr.count; r++) {
                    const it = tr.itemAtIndex(r);
                    if (it && it.row && it.row.indexOf('"bgText":"') >= 0) {
                        const row = JSON.parse(it.row);
                        if (row.bgText)
                            bg.push(row.bgStatus + ": " + row.bgText);
                    }
                }
                const listed = (st.sessions || []).filter(x => x.id === st.session);
                log("codestate " + JSON.stringify({
                    "helpers": st.helpers,
                    "titles": (st.sessions || []).map(x => x.title),
                    "errors": errors,
                    "background": bg,
                    // the open session's rows in the sidebar, by title
                    "listed": listed.map(x => x.title),
                    "project": st.projectName,
                    "session": st.session,
                    "title": st.title,
                    "running": st.running,
                    "mode": st.mode,
                    "think": st.think,
                    "models": st.models ? {
                        "now": st.models.now ? st.models.now.name : null,
                        "need": st.models.need,
                        "think": st.models.think,
                        "plan": st.models.plan ? st.models.plan.id : null,
                        "build": st.models.build ? st.models.build.id : null
                    } : null,
                    "builder": st.card && st.card.with ? st.card.with : null,
                    "card": st.card ? st.card.kind : null,
                    "rows": t.win.code.transcript.count,
                    "review": st.review ? st.review.rows.map(r => r.path) : [],
                    "changes": st.changes ? st.changes.n : 0,
                    "sessions": (st.sessions || []).length,
                    "down": st.down || null,
                    "rules": (st.rules || []).length,
                    "server": st.server,
                    "modelOk": st.modelOk,
                    "alive": t.running.alive,
                    "failed": t.running.failed,
                    "engineFailed": t.running.model ? t.running.model.failed : null,
                    "term": st.term ? Object.assign({}, st.term, {"screen": undefined}) : null,
                    "termUsed": st.review ? st.review.termUsed : null
                }));
                break;
            }
        case "clip":
            // what another app copied
            Tools.copy(arg);
            break;
        case "termscreen":
            log("termscreen\n" + ((t.win.code.st.term || {}).screen || "") + "termscreen end");
            break;
        case "codepane":
            if (arg === "")
                t.win.codePane = false;
            else {
                t.win.codePane = true;
                t.codePane.tab = arg;
            }
            wait = 200;
            break;
        case "codemenu":
            if (arg === "mode")
                t.win.code.modeMenu.openUnder(t.win.code.composer.modeChip);
            else if (arg === "think")
                t.win.code.thinkMenu.openUnder(t.win.code.composer.thinkChip);
            else if (arg === "model")
                t.win.code.modelMenu.openOver(t.win.code.composer.modelChip);
            else if (arg === "more")
                t.win.code.moreMenu.openUnder(t.win.code.moreButton, true);
            else if (arg === "rules")
                t.win.code.rulesMenu.open();
            else if (arg === "project")
                t.sidebar.codeSide.projectMenu.openUnder(t.sidebar.codeSide);
            wait = 200;
            break;
        case "runningpop":
            t.statusBar.runningClicked(t.statusBar.runningChip);
            wait = 200;
            break;
        // the parity work's: a temporary chat, Save, the chat's instructions, the meter's menu,
        // Ctrl+Shift+C
        case "temp":
            t.win.newTempChat();
            wait = 200;
            break;
        case "savechat":
            t.win.messages.saveChat();
            wait = 200;
            break;
        case "chatstate":
            log("chatstate temporary=" + t.win.messages.temporary + " title=" + t.win.messages.title + " messages=" + t.win.messages.messages + " listed=" + (t.win.chats.rowOf(t.win.messages.chatId) >= 0) + " instructions=" + JSON.stringify(t.win.messages.instructions));
            break;
        case "instructions":
            t.chatHeader.instructionsRequested();
            wait = 200;
            break;
        case "instructionstext":
            t.win.instructionsDialog.text = arg;
            break;
        case "instructionssave":
            t.win.instructionsDialog.act();
            wait = 300;
            break;
        case "preset":
            t.chatMenu.presetPicked(arg, (t.win.settings.presets || []).find(p => p.name === arg).prompt);
            wait = 300;
            break;
        case "metermenu":
            t.chatHeader.meterClicked();
            wait = 200;
            break;
        case "copylast":
            t.win.copyLastReply();
            log("copylast msg=" + t.win.messages.lastReply() + " " + JSON.stringify(t.win.messages.copyText(t.win.messages.lastReply()).slice(0, 60)));
            break;
        case "msgreply":
            t.chatView.action("reply", t.win.messages.messages - 1, null);
            break;
        case "edit":
            t.chatView.action("edit", parseInt(arg), null);
            break;
        case "unfocus":
            (t.win.screen === "code" ? t.win.code.transcript : t.chatView).forceActiveFocus();
            break;
        case "renamefolder":
            t.chatList.renameFolder(arg);
            break;
        case "deletechat":
            t.win.chats.remove(t.win.chats.chatId(t.win.chats.find(arg)));
            break;
        case "deletefolder":
            t.win.chats.deleteFolder(arg);
            break;
        case "folderlist":
            log("folders " + t.win.chats.folders + " kept=" + (t.win.chats.find("Kept in a folder") >= 0) + " its folder=" + JSON.stringify(JSON.parse(t.win.chats.chat("parity-folder") || "{}").folder));
            break;
        case "compact":
            t.win.messages.compact();
            break;
        case "editing":
            log("editing " + t.win.messages.editing + " " + JSON.stringify(t.composer.text) + " files=" + t.composer.files.length);
            break;
        case "msgfile":
            {
                const [msg, n] = arg.split(":").map(x => parseInt(x));
                const row = t.win.messages.firstRow(msg);
                t.win.showFile(msg, n, msg < 0 ? t.composer.files : JSON.parse(t.win.messages.data(t.win.messages.index(row, 0), 275)));
                wait = 300;
                break;
            }
        case "summary":
            t.chatView.action("summary", -1, null);
            wait = 300;
            break;
        case "foldermenu":
            t.chatList.folderMenuRequested(arg, t.chatList, Math.round(120 * Theme.zoom), Math.round(60 * Theme.zoom));
            wait = 200;
            break;
        case "views":
            log("views " + t.win.openViews());
            break;
        case "zoom":
            log("zoom " + Theme.zoom + " screen=" + t.win.screen + " streaming=" + t.win.messages.streaming + " pane=" + (t.win.artifact !== null));
            break;
        case "savepage":
            {
                const n = parseInt(arg);
                t.win.openArtifact(t.win.messages.artifactRow(n));
                t.artifactPane.item.saveTo(arg.slice(arg.indexOf(":") + 1));
                wait = 300;
                break;
            }
        case "outside":
            t.artifactPane.item.outsideDialog.ask();
            wait = 300;
            break;
        case "outsidego":
            t.artifactPane.item.outsideDialog.accept();
            wait = 300;
            break;
        default:
            log("unknown step " + s);
        }
        timer.interval = Math.max(1, wait);
        timer.start();
    }

    Component.onCompleted: {
        if (!Backend.testing)
            return;
        Tools.watchFrames(t.win);
        steps = Backend.env("LLM_PANEL_QT_STEPS").split(";").map(s => s.trim()).filter(s => s !== "");
        log("ready steps=" + steps.length);
        Backend.listen();
        timer.start();
    }

    Rectangle {
        id: spinner

        visible: false
        width: 6
        height: 6
        x: 2
        y: t.win.height - 8
        color: Theme.textDim
        RotationAnimation on rotation {
            running: spinner.visible
            loops: Animation.Infinite
            from: 0
            to: 360
            duration: 1000
        }
    }

    NumberAnimation {
        id: codeScroll

        target: t.win.code.transcript
        property: "contentY"
        easing.type: Easing.Linear
        onFinished: t.log("code scrolled to " + Math.round(t.win.code.transcript.contentY))
    }

    // what's on the clipboard, as another field would get it
    TextInput {
        id: paster

        visible: false
    }

    Connections {
        function onStep(line) {
            t.steps.push(line);
            if (!timer.running)
                timer.start();
        }

        enabled: Backend.testing
        target: Backend
    }

    Timer {
        id: timer

        interval: 1
        onTriggered: t.next()
    }

    NumberAnimation {
        id: scroll

        target: t.chatView
        property: "contentY"
        easing.type: Easing.Linear
        onFinished: t.log("scrolled to " + Math.round(t.chatView.contentY))
    }

    Connections {
        function onFrameSwapped() {
            if (!t.firstFrame) {
                t.firstFrame = true;
                t.log("first-frame");
            }
        }

        enabled: Backend.testing && !t.firstFrame
        target: t.win
    }

    // where the pointer is, for the checks that may not click (the first wheel over an artifact).
    // It sits on the window's own item, over everything this overlay is beside: a hover handler
    // on the overlay itself would be the one thing under the pointer, and nothing in the window
    // would light up under it during a test.
    HoverHandler {
        id: hover

        parent: t.win.contentItem
        enabled: Backend.testing
    }

    // where presses land in the window, for the move and resize checks
    PointHandler {
        enabled: Backend.testing
        acceptedButtons: Qt.LeftButton
        onActiveChanged: if (active)
            t.log("press " + Math.round(point.position.x) + "," + Math.round(point.position.y) + " size " + t.win.width + "x" + t.win.height)
    }

    Connections {
        function onVisibilityChanged() {
            t.log("visibility " + t.win.visibility + " size " + t.win.width + "x" + t.win.height);
        }

        function onWidthChanged() {
            t.log("width " + t.win.width);
        }

        function onHeightChanged() {
            t.log("height " + t.win.height);
        }

        enabled: Backend.testing
        target: t.win
    }

    // what Apps did, for the apps checks (qt/kit/apps/apps_drive.py)
    Connections {
        function onFinished(op, id, error) {
            t.log("apps finished " + op + " " + id + (error !== "" ? " error: " + error : ""));
        }

        enabled: Backend.testing
        target: Apps
    }
}
