import { invoke } from "@tauri-apps/api/core";
import { SshProfile } from "../types";
import { escapeHtml, showToast } from "./state";
import { openTerminalAndRunCommand } from "./terminal";

let sshProfiles: SshProfile[] = [];
let sshFilter = "";
let editingProfileId: string | null = null;

function openSshForm(profile?: SshProfile): void {
  const wrap = document.getElementById("ssh-form-wrap");
  const heading = document.getElementById("ssh-form-heading");
  const nameInput = document.getElementById("ssh-name-input") as HTMLInputElement | null;
  const hostInput = document.getElementById("ssh-host-input") as HTMLInputElement | null;
  const userInput = document.getElementById("ssh-user-input") as HTMLInputElement | null;
  const portInput = document.getElementById("ssh-port-input") as HTMLInputElement | null;
  const keyInput = document.getElementById("ssh-key-input") as HTMLInputElement | null;
  if (!wrap || !nameInput || !hostInput) return;

  editingProfileId = profile?.source === "workspace" ? profile.id : null;
  if (heading) heading.textContent = editingProfileId ? "Edit SSH Host" : "Add SSH Host";
  nameInput.value = profile?.name ?? "";
  hostInput.value = profile?.host ?? "";
  if (userInput) userInput.value = profile?.user ?? "";
  if (portInput) portInput.value = String(profile?.port || 22);
  if (keyInput) keyInput.value = profile?.identityFile ?? "";

  wrap.classList.remove("hidden");
  nameInput.focus();
}

function closeSshForm(): void {
  editingProfileId = null;
  document.getElementById("ssh-form-wrap")?.classList.add("hidden");
}

function renderSshProfiles(): void {
  const listEl = document.getElementById("ssh-profile-list");
  const countEl = document.getElementById("ssh-profile-count");
  if (countEl) {
    countEl.textContent = `${sshProfiles.length} ${sshProfiles.length === 1 ? "host" : "hosts"}`;
  }
  if (!listEl) return;

  const q = sshFilter.toLowerCase();
  const visible = sshProfiles.filter(
    (p) =>
      !q ||
      p.name.toLowerCase().includes(q) ||
      p.host.toLowerCase().includes(q) ||
      p.user.toLowerCase().includes(q)
  );

  if (visible.length === 0) {
    listEl.innerHTML = `<div class="rounded-lg border border-white/[0.08] bg-[#141415] p-4 text-xs text-[#85858b]">No SSH hosts found. Add a host here or configure entries in <code class="font-mono text-[#ededed]">~/.ssh/config</code>.</div>`;
    return;
  }

  listEl.innerHTML = "";
  for (const profile of visible) {
    const row = document.createElement("div");
    row.className =
      "flex flex-wrap items-center justify-between gap-3 rounded-lg border border-white/[0.08] bg-[#141415] px-3 py-2.5 transition-colors duration-150 hover:border-white/20";

    const targetDisplay = `${profile.user ? `${profile.user}@` : ""}${profile.host}${profile.port && profile.port !== 22 ? `:${profile.port}` : ""}`;
    const sourceBadge =
      profile.source === "ssh_config" ? "~/.ssh/config" : "Saved";

    const left = document.createElement("div");
    left.className = "min-w-0 flex-1 space-y-0.5";
    left.innerHTML = `
      <div class="flex items-center gap-2">
        <span class="truncate text-xs font-medium text-[#ededed]">${escapeHtml(profile.name)}</span>
        <span class="rounded-md border border-white/[0.08] bg-[#19191b] px-1.5 py-0.5 font-mono text-[10px] text-[#85858b]">${escapeHtml(sourceBadge)}</span>
      </div>
      <div class="flex flex-wrap items-center gap-2 font-mono text-[11px] tabular-nums text-[#a1a1a6]">
        <span class="truncate">${escapeHtml(targetDisplay)}</span>
        ${profile.identityFile ? `<span class="truncate text-[10px] text-[#85858b]">key: ${escapeHtml(profile.identityFile)}</span>` : ""}
      </div>
    `;

    const actions = document.createElement("div");
    actions.className = "flex shrink-0 items-center gap-1.5";

    const connectBtn = document.createElement("button");
    connectBtn.type = "button";
    connectBtn.className = "btn-primary h-7 rounded-lg px-2.5 text-[11px] font-medium";
    connectBtn.textContent = "Connect";
    connectBtn.addEventListener("click", async () => {
      try {
        const cmd = await invoke<string>("ssh_build_command", { profile });
        await openTerminalAndRunCommand(cmd);
        showToast(`Connecting to ${profile.name} in Terminal...`);
      } catch (err) {
        showToast(String(err), true);
      }
    });

    actions.appendChild(connectBtn);

    if (profile.source === "workspace") {
      const editBtn = document.createElement("button");
      editBtn.type = "button";
      editBtn.className = "btn-neutral h-7 rounded-lg px-2 text-[11px] font-medium";
      editBtn.textContent = "Edit";
      editBtn.addEventListener("click", () => openSshForm(profile));

      const delBtn = document.createElement("button");
      delBtn.type = "button";
      delBtn.className = "btn-danger h-7 rounded-lg px-2 text-[11px] font-medium";
      delBtn.textContent = "Delete";
      delBtn.addEventListener("click", async () => {
        try {
          sshProfiles = await invoke<SshProfile[]>("ssh_delete_profile", { id: profile.id });
          renderSshProfiles();
        } catch (err) {
          showToast(String(err), true);
        }
      });

      actions.append(editBtn, delBtn);
    }

    row.append(left, actions);
    listEl.appendChild(row);
  }
}

export async function loadSshProfiles(): Promise<void> {
  try {
    sshProfiles = await invoke<SshProfile[]>("ssh_list_profiles");
    renderSshProfiles();
  } catch {
    sshProfiles = [];
    renderSshProfiles();
  }
}

export function setupSshEvents(): void {
  document.getElementById("ssh-add-btn")?.addEventListener("click", () => openSshForm());
  document.getElementById("ssh-cancel-btn")?.addEventListener("click", () => closeSshForm());
  document.getElementById("ssh-filter-input")?.addEventListener("input", (event) => {
    sshFilter = ((event.target as HTMLInputElement).value || "").trim();
    renderSshProfiles();
  });

  document.getElementById("ssh-profile-form")?.addEventListener("submit", async (event) => {
    event.preventDefault();
    const name = ((document.getElementById("ssh-name-input") as HTMLInputElement | null)?.value || "").trim();
    const host = ((document.getElementById("ssh-host-input") as HTMLInputElement | null)?.value || "").trim();
    const user = ((document.getElementById("ssh-user-input") as HTMLInputElement | null)?.value || "").trim();
    const port = Number((document.getElementById("ssh-port-input") as HTMLInputElement | null)?.value || "22") || 22;
    const identityFile =
      ((document.getElementById("ssh-key-input") as HTMLInputElement | null)?.value || "").trim() || null;

    try {
      sshProfiles = await invoke<SshProfile[]>("ssh_save_profile", {
        input: {
          id: editingProfileId,
          name,
          host,
          user,
          port,
          identityFile,
        },
      });
      closeSshForm();
      renderSshProfiles();
      showToast(`Saved SSH host "${name}".`);
    } catch (err) {
      showToast(String(err), true);
    }
  });
}
