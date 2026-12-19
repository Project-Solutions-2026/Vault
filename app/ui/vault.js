// Vault: the wallet app. Talks to the vault_* commands in src/wallet.
(() => {
  "use strict";
  const tauri = window.__TAURI__;
  const invoke = (cmd, args) => tauri.core.invoke(cmd, args);
  const $ = (id) => document.getElementById(id);
  const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text !== undefined) e.textContent = text; return e; };

  const ICON = { btc: "₿", ltc: "Ł", doge: "Ð", eth: "Ξ", usdt: "₮", usdc: "$", sol: "◎" };
  const v = { assets: [], current: "btc", timer: null, idle: null, test: false };

  // ---------------------------------------------------------------- screens
  function screen(name) {
    for (const id of ["v-welcome", "v-flow", "v-locked", "v-app"]) $(id).classList.toggle("hidden", id !== name);
  }

  async function load() {
    let st;
    try { st = await invoke("vault_status"); } catch (e) { return; }
    if (!st.exists) { screen("v-welcome"); return; }
    if (!st.unlocked) { screen("v-locked"); $("v-unlock-pw").focus(); return; }
    screen("v-app");
    v.test = st.test;
    $("v-test-badge").classList.toggle("hidden", !st.test);
    await renderAssets();
    await openAsset(v.current, true);
    refreshAll();
    clearInterval(v.timer);
    v.timer = setInterval(() => refreshOne(v.current, true), 60000);
  }

  // Lock after 10 idle minutes.
  function touch() {
    clearTimeout(v.idle);
    v.idle = setTimeout(lockVault, 10 * 60 * 1000);
  }
  async function lockVault() {
    clearInterval(v.timer); clearTimeout(v.idle);
    closeModal();
    try { await invoke("vault_lock"); } catch (e) { /* ignore */ }
    load();
  }
  ["mousedown", "keydown"].forEach((ev) => document.addEventListener(ev, touch));
  $("v-lock").addEventListener("click", lockVault);

  $("v-locked").addEventListener("submit", async (e) => {
    e.preventDefault();
    const msg = $("v-unlock-msg");
    msg.textContent = "Checking...";
    try {
      const ok = await invoke("vault_unlock", { password: $("v-unlock-pw").value });
      $("v-unlock-pw").value = "";
      if (!ok) { msg.textContent = "That Vault password isn't right."; return; }
      msg.textContent = "";
      touch();
      load();
    } catch (err) { msg.textContent = String(err); }
  });

  // ---------------------------------------------------------------- creating and restoring
  function flow(...nodes) { const f = $("v-flow"); f.textContent = ""; f.append(...nodes); screen("v-flow"); }
  function back(to) { const b = el("button", "secondary", "Back"); b.type = "button"; b.addEventListener("click", to); return b; }
  function pwFields() {
    const p1 = el("input"); p1.type = "password"; p1.placeholder = "New Vault password (at least 8 characters)"; p1.setAttribute("aria-label", "New Vault password");
    const p2 = el("input"); p2.type = "password"; p2.placeholder = "Type it again"; p2.setAttribute("aria-label", "Repeat Vault password");
    return [p1, p2];
  }
  function checkPw(p1, p2) {
    if (p1.value.length < 8) return "Use at least 8 characters for the Vault password.";
    if (p1.value !== p2.value) return "The two passwords don't match.";
    return "";
  }

  $("v-start-new").addEventListener("click", () => newWallet(12));
  $("v-start-restore").addEventListener("click", restoreWallet);

  async function newWallet(count) {
    let words;
    try { words = await invoke("vault_new_phrase", { words: count }); } catch (e) { flow(el("p", "error", String(e))); return; }
    const grid = el("ol", "v-words");
    words.forEach((w) => grid.append(el("li", "", w)));
    const size = el("div", "v-seg");
    for (const n of [12, 24]) {
      const b = el("button", n === count ? "on" : "", n + " words"); b.type = "button";
      b.addEventListener("click", () => newWallet(n));
      size.append(b);
    }
    const next = el("button", "primary", "I've written it down"); next.type = "button";
    next.addEventListener("click", () => confirmWords(words));
    flow(
      el("h2", "", "Your recovery phrase"),
      el("p", "muted", "Write these words down on paper, in order, and keep them somewhere safe and offline. They're the only way to get your coins back if this computer is lost. Anyone who sees them can take your coins."),
      size, grid,
      row(back(load), next),
    );
  }

  function confirmWords(words) {
    // Ask for three words at random positions.
    const picks = [];
    while (picks.length < 3) { const i = Math.floor(Math.random() * words.length); if (!picks.includes(i)) picks.push(i); }
    picks.sort((a, b) => a - b);
    const inputs = picks.map((i) => { const x = el("input"); x.placeholder = "Word " + (i + 1); x.setAttribute("aria-label", "Word " + (i + 1)); x.autocomplete = "off"; x.spellcheck = false; return x; });
    const msg = el("p", "error");
    const go = el("button", "primary", "Check"); go.type = "button";
    go.addEventListener("click", () => {
      const ok = picks.every((i, n) => inputs[n].value.trim().toLowerCase() === words[i]);
      if (!ok) { msg.textContent = "That doesn't match. Check what you wrote down."; return; }
      setPassword((password) => invoke("vault_create", { password }));
    });
    flow(el("h2", "", "Check your phrase"), el("p", "muted", "Type these words from what you wrote down."), ...inputs, msg, row(back(() => newWallet(words.length)), go));
    inputs[0].focus();
  }

  function setPassword(make) {
    const [p1, p2] = pwFields();
    const msg = el("p", "error");
    const go = el("button", "primary", "Create Vault"); go.type = "button";
    go.addEventListener("click", async () => {
      const bad = checkPw(p1, p2); if (bad) { msg.textContent = bad; return; }
      go.disabled = true; msg.textContent = "Setting up...";
      try { await make(p1.value); p1.value = p2.value = ""; touch(); load(); }
      catch (e) { msg.textContent = String(e); go.disabled = false; }
    });
    flow(el("h2", "", "Choose a Vault password"),
      el("p", "muted", "You'll need it to open Vault, to send, and to see your recovery phrase. If you forget it, you can restore Vault from your recovery phrase."),
      p1, p2, msg, row(back(load), go));
    p1.focus();
  }

  function restoreWallet() {
    let numbers = false;
    const seg = el("div", "v-seg");
    const wb = el("button", "on", "Words"), nb = el("button", "", "BIP39 numbers");
    wb.type = nb.type = "button";
    seg.append(wb, nb);
    const area = el("textarea", "v-phrase"); area.rows = 4; area.spellcheck = false; area.autocomplete = "off";
    area.placeholder = "Type or paste your 12 or 24 words, separated by spaces";
    const pick = (n) => {
      numbers = n; wb.classList.toggle("on", !n); nb.classList.toggle("on", n);
      area.placeholder = n ? "Type your 12 or 24 numbers (1 to 2048), separated by spaces" : "Type or paste your 12 or 24 words, separated by spaces";
    };
    wb.addEventListener("click", () => pick(false)); nb.addEventListener("click", () => pick(true));
    const [p1, p2] = pwFields();
    const msg = el("p", "error");
    const go = el("button", "primary", "Restore"); go.type = "button";
    go.addEventListener("click", async () => {
      const bad = checkPw(p1, p2); if (bad) { msg.textContent = bad; return; }
      go.disabled = true; msg.textContent = "Restoring...";
      try { await invoke("vault_restore", { password: p1.value, text: area.value, numbers }); area.value = p1.value = p2.value = ""; touch(); load(); }
      catch (e) { msg.textContent = String(e); go.disabled = false; }
    });
    flow(el("h2", "", "Restore a wallet"), el("p", "muted", "Your phrase works the same as in Electrum, Exodus, Trezor, MetaMask and Phantom."), seg, area,
      el("p", "muted small", "Then choose a Vault password for this computer:"), p1, p2, msg, row(back(load), go));
    area.focus();
  }

  function row(...nodes) { const r = el("div", "modal-buttons"); r.append(...nodes); return r; }

  // ---------------------------------------------------------------- balances
  async function renderAssets() {
    try { v.assets = await invoke("vault_overview"); } catch (e) { return; }
    const list = $("v-assets"); list.textContent = "";
    for (const a of v.assets.filter((x) => x.available)) {
      const b = el("button", "v-asset" + (a.id === v.current ? " on" : ""));
      b.type = "button";
      const ic = el("span", "v-ic v-ic-" + a.id, ICON[a.id] || a.symbol[0]);
      const txt = el("span", "v-asset-text");
      txt.append(el("span", "v-asset-name", a.name), el("span", "v-asset-bal", a.balance + " " + a.symbol));
      b.append(ic, txt);
      b.addEventListener("click", () => openAsset(a.id, false));
      list.append(b);
    }
    if (!v.assets.some((a) => a.id === v.current && a.available)) v.current = "btc";
  }

  let busy = {};
  async function refreshOne(id, quiet) {
    if (busy[id]) return;
    busy[id] = true;
    if (!quiet && id === v.current) { const s = $("v-checked"); if (s) s.textContent = "Checking..."; }
    try {
      const data = await invoke("vault_refresh", { assetId: id });
      if (id === v.current) renderDetail(data);
    } catch (e) {
      if (id === v.current) { const s = $("v-checked"); if (s) s.textContent = String(e); }
    } finally { busy[id] = false; await renderAssets(); }
  }

  async function refreshAll() {
    for (const a of v.assets.filter((x) => x.available)) {
      // Dogecoin's free server has tight limits: at most every 10 minutes unless asked.
      if (a.id === "doge" && Date.now() - (a.checked || 0) < 10 * 60 * 1000) continue;
      if (a.id === "usdt" || a.id === "usdc") { if (Date.now() - (a.checked || 0) < 60000) continue; }
      await refreshOne(a.id, true);
    }
  }

  async function openAsset(id, skipRefresh) {
    v.current = id;
    document.querySelectorAll(".v-asset").forEach((b, i) => b.classList.toggle("on", v.assets.filter((x) => x.available)[i]?.id === id));
    try { renderDetail(await invoke("vault_coin", { assetId: id })); } catch (e) { return; }
    if (!skipRefresh) refreshOne(id, false);
  }

  function when(ms) {
    if (!ms) return "";
    const d = new Date(ms);
    return d.toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" }) + ", " + d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  }

  function renderDetail(data) {
    const a = data.asset;
    const box = $("v-detail"); box.textContent = "";
    const head = el("div", "v-head");
    head.append(el("span", "v-ic big v-ic-" + a.id, ICON[a.id] || a.symbol[0]));
    const t = el("div"); t.append(el("h2", "", a.name), el("span", "muted", a.symbol + (data.test ? " on a test network" : "")));
    head.append(t);
    box.append(head);
    const bal = el("div", "v-balance", a.balance + " " + a.symbol);
    box.append(bal);
    if (a.pending) box.append(el("div", "v-pending", "+ " + a.pending + " " + a.symbol + " waiting to confirm"));
    const acts = el("div", "v-actions");
    const rb = el("button", "primary", "Receive"); rb.type = "button"; rb.addEventListener("click", () => receive(a));
    const sb = el("button", "primary", "Send"); sb.type = "button"; sb.addEventListener("click", () => send(a));
    const fb = el("button", "secondary", "Refresh"); fb.type = "button"; fb.addEventListener("click", () => refreshOne(a.id, false));
    acts.append(rb, sb, fb);
    box.append(acts);
    const checked = el("p", "muted small", a.checked ? "Last checked " + when(a.checked) : "Not checked yet");
    checked.id = "v-checked";
    box.append(checked);

    box.append(el("h3", "v-h3", "History"));
    const list = el("div", "v-history");
    if (!data.history.length) list.append(el("p", "muted", a.id === "eth" || a.id === "usdt" || a.id === "usdc"
      ? "Sends you make from Vault show here. Free Ethereum servers don't list incoming payments: use the explorer link below to see everything."
      : "Nothing yet."));
    for (const h of data.history) {
      const r = el("div", "v-tx");
      const left = el("div");
      left.append(el("span", "v-tx-dir", h.incoming ? "Received" : "Sent"), el("span", "muted small", when(h.time) || "Just now"));
      const right = el("div", "v-tx-right");
      right.append(el("span", "v-tx-amt " + (h.incoming ? "in" : "out"), (h.incoming ? "+" : "-") + h.amount + " " + a.symbol));
      right.append(el("span", "v-tx-status " + h.status, h.status === "confirmed" ? "Confirmed" : h.status === "failed" ? "Failed" : "Pending"));
      const link = el("button", "link-btn small", "Copy link"); link.type = "button";
      link.addEventListener("click", () => copy(h.link, link));
      right.append(link);
      r.append(left, right);
      list.append(r);
    }
    box.append(list);
    if (data.explorer) {
      const x = el("button", "link-btn small", "Copy explorer link for this address"); x.type = "button";
      x.addEventListener("click", () => copy(data.explorer, x));
      box.append(x);
    }
  }

  async function copy(text, btn) {
    try {
      await navigator.clipboard.writeText(text);
      if (btn) { const old = btn.textContent; btn.textContent = "Copied"; setTimeout(() => (btn.textContent = old), 1500); }
    } catch (e) { if (btn) btn.textContent = "Couldn't copy"; }
  }

  // ---------------------------------------------------------------- modal
  function modal(...nodes) {
    const c = $("v-modal-card"); c.textContent = ""; c.append(...nodes);
    $("v-modal").classList.remove("hidden");
  }
  function closeModal() { $("v-modal").classList.add("hidden"); $("v-modal-card").textContent = ""; }
  function closeBtn(label) { const b = el("button", "secondary", label || "Close"); b.type = "button"; b.addEventListener("click", closeModal); return b; }
  $("v-modal").addEventListener("mousedown", (e) => { if (e.target === $("v-modal")) closeModal(); });
  document.addEventListener("keydown", (e) => { if (e.key === "Escape" && !$("v-modal").classList.contains("hidden")) closeModal(); });

  // ---------------------------------------------------------------- receive
  async function receive(a, next) {
    let r;
    try { r = await invoke("vault_receive", { assetId: a.id, next: !!next }); } catch (e) { modal(el("p", "error", String(e)), row(closeBtn())); return; }
    const qr = el("div", "v-qr"); qr.innerHTML = r.qr;
    const addr = el("div", "v-addr", r.address);
    const copyB = el("button", "primary", "Copy address"); copyB.type = "button"; copyB.addEventListener("click", () => copy(r.address, copyB));
    const dl = el("button", "secondary", "Download QR code"); dl.type = "button"; dl.addEventListener("click", () => downloadQr(r, a, dl));
    const nodes = [el("h3", "", "Receive " + a.symbol), qr, addr];
    if (r.note) nodes.push(el("p", "v-note", r.note));
    if (v.test) nodes.push(el("p", "v-note", "This is a test network address. Don't send real coins to it."));
    const btns = row();
    if (r.fresh) {
      const nx = el("button", "secondary", "New address"); nx.type = "button";
      nx.title = "Use a fresh address each time for more privacy. Old ones keep working.";
      nx.addEventListener("click", () => receive(a, true));
      btns.append(nx);
    }
    btns.append(dl, copyB, closeBtn());
    nodes.push(btns);
    modal(...nodes);
  }

  // Draws the QR code with the address under it and saves it as a PNG.
  async function downloadQr(r, a, btn) {
    const W = 720, pad = 48;
    const lines = r.address.match(/.{1,36}/g) || [r.address];
    const H = W + 90 + lines.length * 34;
    const c = document.createElement("canvas"); c.width = W; c.height = H;
    const g = c.getContext("2d");
    g.fillStyle = "#ffffff"; g.fillRect(0, 0, W, H);
    // Draw the QR squares directly: sharp, and works in every web engine.
    const n = r.modules.length, cell = Math.floor((W - pad * 2) / n), off = Math.floor((W - cell * n) / 2);
    g.fillStyle = "#0e0f13";
    r.modules.forEach((rowBits, y) => { for (let x = 0; x < n; x++) if (rowBits[x] === "1") g.fillRect(off + x * cell, off + y * cell, cell, cell); });
    g.fillStyle = "#0e0f13"; g.textAlign = "center";
    g.font = "600 28px Inter, Segoe UI, sans-serif";
    g.fillText(a.name + " (" + a.symbol + ")" + (v.test ? " - test network" : ""), W / 2, W - 4);
    g.font = "24px Consolas, monospace";
    lines.forEach((l, i) => g.fillText(l, W / 2, W + 44 + i * 34));
    const b64 = c.toDataURL("image/png").split(",")[1];
    try {
      const path = await save({ defaultPath: a.symbol.toLowerCase() + "-address-qr.png", filters: [{ name: "PNG image", extensions: ["png"] }] });
      if (!path) return;
      await invoke("vault_save_file", { path, data: b64 });
      btn.textContent = "Saved";
      setTimeout(() => (btn.textContent = "Download QR code"), 1500);
    } catch (e) { btn.textContent = "Couldn't save"; }
  }

  async function openFile(options) {
    const d = tauri && tauri.dialog;
    if (d && d.open) return d.open(options);
    return invoke("plugin:dialog|open", { options });
  }

  async function save(options) {
    const d = tauri && tauri.dialog;
    if (d && d.save) return d.save(options);
    return invoke("plugin:dialog|save", { options });
  }

  // ---------------------------------------------------------------- send
  function send(a) {
    let max = false, speed = "normal";
    const to = el("input", "v-mono"); to.placeholder = "Address to send to"; to.spellcheck = false; to.autocomplete = "off"; to.setAttribute("aria-label", "Address to send to");
    const paste = el("button", "secondary", "Paste"); paste.type = "button";
    const scanB = el("button", "secondary", "QR image"); scanB.type = "button"; scanB.title = "Read the address from a picture of a QR code";
    const toRow = el("div", "v-inline"); toRow.append(to, paste, scanB);
    const toMsg = el("p", "v-check");
    const amt = el("input"); amt.placeholder = "Amount in " + a.symbol; amt.inputMode = "decimal"; amt.setAttribute("aria-label", "Amount");
    const maxB = el("button", "secondary", "Max"); maxB.type = "button";
    const amtRow = el("div", "v-inline"); amtRow.append(amt, maxB);
    const seg = el("div", "v-seg");
    const speeds = [["slow", "Slow"], ["normal", "Normal"], ["fast", "Fast"]];
    const sbs = speeds.map(([k, label]) => { const b = el("button", k === speed ? "on" : "", label); b.type = "button"; b.addEventListener("click", () => { speed = k; sbs.forEach((x, i) => x.classList.toggle("on", speeds[i][0] === k)); }); return b; });
    seg.append(...sbs);
    const showSpeed = a.id !== "sol";
    const msg = el("p", "error");
    const review = el("button", "primary", "Review"); review.type = "button";

    let checkT;
    const check = async () => {
      const t = to.value.trim();
      if (!t) { toMsg.textContent = ""; toMsg.className = "v-check"; return false; }
      try { await invoke("vault_check_address", { assetId: a.id, address: t }); toMsg.textContent = "Looks right for " + a.name + (v.test ? " (test network)" : "") + "."; toMsg.className = "v-check ok"; return true; }
      catch (e) { toMsg.textContent = String(e); toMsg.className = "v-check bad"; return false; }
    };
    to.addEventListener("input", () => { clearTimeout(checkT); checkT = setTimeout(check, 250); });
    paste.addEventListener("click", async () => {
      try { to.value = (await navigator.clipboard.readText()).trim(); check(); }
      catch (e) { to.focus(); toMsg.textContent = "Press Ctrl+V to paste."; toMsg.className = "v-check"; }
    });
    scanB.addEventListener("click", async () => {
      let path;
      try { path = await openFile({ multiple: false, directory: false, title: "Choose a picture of the QR code", filters: [{ name: "Pictures", extensions: ["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff"] }] }); }
      catch (e) { return; }
      if (Array.isArray(path)) path = path[0];
      if (path && typeof path === "object" && path.path) path = path.path;
      if (!path) return;
      scanB.disabled = true; toMsg.textContent = "Reading the QR code..."; toMsg.className = "v-check";
      try {
        const r = await invoke("vault_scan_qr", { assetId: a.id, path });
        to.value = r.address;
        if (r.amount) { if (max) maxB.click(); amt.value = r.amount; }
        await check();
        if (r.amount) toMsg.textContent += " Amount " + r.amount + " " + a.symbol + " filled in from the code; check it.";
      } catch (e) { toMsg.textContent = String(e); toMsg.className = "v-check bad"; }
      finally { scanB.disabled = false; }
    });
    maxB.addEventListener("click", () => {
      max = !max; maxB.classList.toggle("on", max);
      amt.disabled = max; amt.value = max ? "Everything (minus the fee)" : "";
    });
    review.addEventListener("click", async () => {
      msg.textContent = "";
      if (!(await check())) { msg.textContent = toMsg.textContent || "Paste the address to send to."; return; }
      review.disabled = true; review.textContent = "Working out the fee...";
      try {
        const q = await invoke("vault_quote", { assetId: a.id, to: to.value.trim(), amount: max ? "" : amt.value, speed, max });
        confirmSend(a, { to: to.value.trim(), amount: max ? "" : amt.value, speed, max }, q);
      } catch (e) { msg.textContent = String(e); review.disabled = false; review.textContent = "Review"; }
    });
    const nodes = [el("h3", "", "Send " + a.symbol), el("label", "v-label", "To"), toRow, toMsg, el("label", "v-label", "Amount"), amtRow];
    if (showSpeed) nodes.push(el("label", "v-label", "Speed"), seg, el("p", "muted small", "Faster costs a higher network fee."));
    if (a.id === "usdt" || a.id === "usdc") nodes.push(el("p", "v-note", "Sending " + a.symbol + " needs a little ETH for the network fee."));
    nodes.push(msg, row(closeBtn("Cancel"), review));
    modal(...nodes);
    to.focus();
  }

  function confirmSend(a, req, q) {
    const tbl = el("div", "v-review");
    const line = (k, val) => { const r = el("div"); r.append(el("span", "muted", k), el("span", "v-mono", val)); tbl.append(r); };
    line("To", req.to);
    line("Amount", q.amount + " " + a.symbol);
    line("Network fee", q.fee + " " + q.feeSymbol);
    if (q.total) line("Total", q.total + " " + a.symbol);
    const pw = el("input"); pw.type = "password"; pw.placeholder = "Vault password"; pw.setAttribute("aria-label", "Vault password");
    const msg = el("p", "error");
    const go = el("button", "primary", "Send now"); go.type = "button";
    const nodes = [el("h3", "", "Check and send"), tbl];
    if (q.note) nodes.push(el("p", "v-note", q.note));
    nodes.push(el("p", "v-note warn", "Payments can't be cancelled or reversed. Check the address carefully."));
    if (v.test) nodes.push(el("p", "v-note", "Test network: these coins have no value."));
    nodes.push(pw, msg, row(closeBtn("Cancel"), go));
    go.addEventListener("click", async () => {
      if (!pw.value) { msg.textContent = "Enter your Vault password."; return; }
      go.disabled = true; go.textContent = "Sending..."; msg.textContent = "";
      try {
        const r = await invoke("vault_send", { password: pw.value, assetId: a.id, to: req.to, amount: req.amount, speed: req.speed, max: req.max });
        pw.value = "";
        const id = el("div", "v-addr small", r.txid);
        const cl = el("button", "secondary", "Copy link"); cl.type = "button"; cl.addEventListener("click", () => copy(r.link, cl));
        modal(el("h3", "", "Sent"), el("p", "muted", "Your payment is on its way. It shows as pending until the network confirms it."), id, row(cl, closeBtn("Done")));
        setTimeout(() => refreshOne(a.id, true), 4000);
      } catch (e) { msg.textContent = String(e); go.disabled = false; go.textContent = "Send now"; }
    });
    modal(...nodes);
    pw.focus();
  }

  // ---------------------------------------------------------------- settings
  $("v-open-settings").addEventListener("click", settings);

  async function settings() {
    let s;
    try { s = await invoke("vault_settings"); } catch (e) { return; }
    const sec = (title) => { const d = el("div", "v-set"); d.append(el("h4", "", title)); return d; };

    const rec = sec("Recovery phrase");
    rec.append(el("p", "muted small", "See or save your phrase as words, or as BIP39 numbers (each word's position in the list, 1 to 2048)."));
    const showB = el("button", "secondary", "Show"); showB.type = "button"; showB.addEventListener("click", () => reveal(false));
    const dlB = el("button", "secondary", "Download .txt"); dlB.type = "button"; dlB.addEventListener("click", () => reveal(true));
    rec.append(row(showB, dlB));

    const net = sec("Test networks");
    const tg = el("label", "v-toggle");
    const cb = el("input"); cb.type = "checkbox"; cb.checked = s.test;
    tg.append(cb, el("span", "", "Use test networks (coins with no value, for trying things out)"));
    cb.addEventListener("change", async () => { await invoke("vault_set_test", { on: cb.checked }); closeModal(); v.current = "btc"; load(); });
    net.append(tg);

    const srv = sec("Servers");
    srv.append(el("p", "muted small", "Vault uses public servers unless you set your own node. They can see your addresses and IP address; your own node keeps that private."));
    for (const x of s.servers) {
      const r = el("div", "v-server");
      const name = el("span", "v-server-name", x.name);
      const kind = el("select");
      const kinds = x.id === "eth" || x.id === "sol" ? [["rpc", "JSON-RPC"]] : x.id === "doge" ? [["blockbook", "Blockbook"], ["blockcypher", "BlockCypher"], ["esplora", "Esplora"]] : [["esplora", "Esplora / mempool"], ["blockbook", "Blockbook"]];
      for (const [k, label] of kinds) { const o = el("option", "", label); o.value = k; kind.append(o); }
      kind.value = (x.own && x.own.kind) || x.default.kind;
      const url = el("input", "v-mono"); url.placeholder = x.default.url || "https://your-node"; url.value = (x.own && x.own.url) || "";
      const sv = el("button", "secondary", "Save"); sv.type = "button";
      sv.addEventListener("click", async () => {
        try { await invoke("vault_set_server", { assetId: x.id, kind: kind.value, url: url.value }); sv.textContent = url.value ? "Saved" : "Using public"; }
        catch (e) { sv.textContent = "Check address"; }
        setTimeout(() => (sv.textContent = "Save"), 1500);
      });
      r.append(name, kind, url, sv);
      srv.append(r);
    }

    const pwS = sec("Vault password");
    const chB = el("button", "secondary", "Change password"); chB.type = "button"; chB.addEventListener("click", changePw);
    pwS.append(row(chB));

    const del = sec("Delete wallet");
    del.append(el("p", "muted small", "Deletes the wallet from this computer. Your coins stay on the blockchain: you can get them back only with your recovery phrase."));
    const dB = el("button", "secondary danger", "Delete wallet"); dB.type = "button";
    dB.addEventListener("click", () => { closeModal(); removeVault(); });
    del.append(row(dB));

    const about = sec("About");
    const ver = el("p", "muted small", "Vault");
    invoke("app_version").then((x) => (ver.textContent = "Vault " + x + " by Project Solutions. Free and open source under the MIT licence.")).catch(() => {});
    const srcB = el("button", "secondary", "Source code"); srcB.type = "button";
    srcB.addEventListener("click", () => invoke("open_link", { url: "https://github.com/Project-Solutions-2026/Vault" }).catch(() => {}));
    about.append(ver, row(srcB));

    modal(el("h3", "", "Vault settings"), rec, net, srv, pwS, del, about, row(closeBtn()));
  }

  function reveal(download) {
    let format = "words";
    const seg = el("div", "v-seg");
    const wb = el("button", "on", "Seed phrase"), nb = el("button", "", "BIP39 numbers");
    wb.type = nb.type = "button";
    wb.addEventListener("click", () => { format = "words"; wb.classList.add("on"); nb.classList.remove("on"); });
    nb.addEventListener("click", () => { format = "numbers"; nb.classList.add("on"); wb.classList.remove("on"); });
    seg.append(wb, nb);
    const pw = el("input"); pw.type = "password"; pw.placeholder = "Vault password"; pw.setAttribute("aria-label", "Vault password");
    const msg = el("p", "error");
    const go = el("button", "primary", download ? "Save .txt" : "Show"); go.type = "button";
    const warn = el("p", "v-note warn", download
      ? "A .txt file isn't encrypted. Anyone who opens it can take your coins. Save it somewhere offline, like a USB stick you keep safe, and never in cloud storage or email."
      : "Make sure nobody can see your screen. Anyone who sees this can take your coins.");
    go.addEventListener("click", async () => {
      if (!pw.value) { msg.textContent = "Enter your Vault password."; return; }
      msg.textContent = "";
      const label = go.textContent;
      go.disabled = true; go.textContent = "Checking...";
      try {
        if (download) {
          const path = await save({ defaultPath: format === "numbers" ? "vault-bip39-numbers.txt" : "vault-recovery-phrase.txt", filters: [{ name: "Text file", extensions: ["txt"] }] });
          if (!path) return;
          await invoke("vault_export", { password: pw.value, format, path });
          pw.value = "";
          modal(el("h3", "", "Saved"), el("p", "muted", "Your recovery " + (format === "numbers" ? "numbers are" : "phrase is") + " saved. Keep that file offline and private, or print it and delete the file."), row(closeBtn()));
        } else {
          const text = await invoke("vault_reveal", { password: pw.value, format });
          pw.value = "";
          const pre = el("pre", "v-words-text", text);
          modal(el("h3", "", format === "numbers" ? "Your BIP39 numbers" : "Your recovery phrase"),
            el("p", "muted small", format === "numbers" ? "Each number is a word's position in the BIP39 English list, counting from 1." : "Keep these words in this order."),
            pre, el("p", "v-note warn", "Close this when you're done."), row(closeBtn("Done")));
        }
      } catch (e) { msg.textContent = String(e); }
      finally { go.disabled = false; go.textContent = label; }
    });
    modal(el("h3", "", download ? "Download recovery as .txt" : "Show recovery phrase"), seg, warn, pw, msg, row(closeBtn("Cancel"), go));
    pw.focus();
  }

  function changePw() {
    const old = el("input"); old.type = "password"; old.placeholder = "Current Vault password";
    const [p1, p2] = pwFields();
    const msg = el("p", "error");
    const go = el("button", "primary", "Change"); go.type = "button";
    go.addEventListener("click", async () => {
      const bad = checkPw(p1, p2); if (bad) { msg.textContent = bad; return; }
      go.disabled = true; go.textContent = "Changing...";
      try { await invoke("vault_change_password", { old: old.value, new: p1.value }); modal(el("h3", "", "Password changed"), row(closeBtn())); }
      catch (e) { msg.textContent = String(e); go.disabled = false; go.textContent = "Change"; }
    });
    modal(el("h3", "", "Change Vault password"), old, p1, p2, msg, row(closeBtn("Cancel"), go));
    old.focus();
  }

  function removeVault() {
    const pw = el("input"); pw.type = "password"; pw.placeholder = "Vault password";
    const msg = el("p", "error");
    const go = el("button", "primary danger-bg", "Delete for good"); go.type = "button";
    go.addEventListener("click", async () => {
      try { await invoke("vault_delete", { password: pw.value }); closeModal(); load(); }
      catch (e) { msg.textContent = String(e); }
    });
    modal(el("h3", "", "Delete this wallet?"),
      el("p", "v-note warn", "This can't be undone. Without your recovery phrase, any coins in this wallet will be lost forever. Make sure you have it written down first."),
      pw, msg, row(closeBtn("Cancel"), go));
    pw.focus();
  }

  window.vaultUi = { modal, closeModal, row, closeBtn, el };
  load();
})();
