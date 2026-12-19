// Updates: Vault never updates by itself. This lists the signed versions and installs one only when asked.
(() => {
  "use strict";
  const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args);
  const $ = (id) => document.getElementById(id);
  const ui = window.vaultUi;
  const { el, row, closeBtn, modal } = ui;

  function cmp(a, b) {
    const pa = a.split(/[.-]/).map((x) => parseInt(x, 10) || 0), pb = b.split(/[.-]/).map((x) => parseInt(x, 10) || 0);
    for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
      const d = (pa[i] || 0) - (pb[i] || 0);
      if (d) return d;
    }
    return 0;
  }

  function table(ov, status) {
    let newer = false;
    const t = el("table", "versions");
    const head = el("tr");
    for (const h of ["Version", "Date", "What changed", ""]) head.append(el("th", "", h));
    t.append(head);
    for (const v of ov.versions) {
      const tr = el("tr");
      tr.append(el("td", "", v.version), el("td", "", v.date || "-"), el("td", "notes", v.notes || (v.installed ? "The version you are using." : "")));
      const act = el("td");
      if (v.installed) {
        act.append(el("span", "tag", "Installed"));
      } else if (v.available_here) {
        const isNewer = cmp(v.version, ov.installed) > 0;
        if (isNewer) newer = true;
        const b = el("button", "secondary small-btn", isNewer ? "Update to this" : (v.downloaded ? "Go back to this" : "Install this"));
        b.type = "button";
        b.addEventListener("click", () => install(v.version, isNewer, status));
        act.append(b);
      } else {
        act.className = "muted small";
        act.textContent = "Not for this computer";
      }
      tr.append(act);
      t.append(tr);
    }
    $("update-dot").classList.toggle("hidden", !newer);
    return { t, newer };
  }

  async function install(version, isNewer, status) {
    const label = isNewer ? "Update to " + version : "Switch to " + version;
    const yes = el("button", "primary", label); yes.type = "button";
    yes.addEventListener("click", async () => {
      yes.disabled = true;
      status.textContent = "Downloading and checking the signature...";
      try { status.textContent = await invoke("updates_install", { version }); }
      catch (e) { status.textContent = String(e); yes.disabled = false; }
    });
    modal(el("h3", "", label + "?"),
      el("p", "muted", "Vault will close while it's installed. Your wallet stays on this computer, locked with your password."),
      status, row(closeBtn("Cancel"), yes));
  }

  async function open() {
    const status = el("p", "muted small", "");
    const holder = el("div", "v-updates");
    const check = el("button", "secondary", "Check now"); check.type = "button";
    const show = (ov) => {
      holder.textContent = "";
      const { t, newer } = table(ov, status);
      if (ov.versions.length) holder.append(t);
      if (!ov.checked) status.textContent = "Not checked yet.";
      return newer;
    };
    check.addEventListener("click", async () => {
      check.disabled = true;
      status.textContent = "Checking...";
      try {
        const newer = show(await invoke("updates_check"));
        status.textContent = newer ? "A newer version is available." : "You have the newest version.";
      } catch (e) { status.textContent = String(e); }
      finally { check.disabled = false; }
    });
    modal(el("h3", "", "Updates"),
      el("p", "muted small", "Vault never updates by itself. Every version is checked against the Project Solutions signature before it runs, and you can go back to an earlier one."),
      holder, status, row(check, closeBtn()));
    try { show(await invoke("updates_overview")); } catch (e) { status.textContent = String(e); }
  }

  for (const id of ["v-welcome-updates", "v-locked-updates", "v-app-updates"]) $(id).addEventListener("click", open);
})();
