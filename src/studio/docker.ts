import { invoke } from "@tauri-apps/api/core";
import { DockerWorkspaceStatus } from "../types";
import { escapeHtml, showToast, switchTab } from "./state";
import { openTerminalAndRunCommand } from "./terminal";

let dockerStatus: DockerWorkspaceStatus | null = null;
let dockerFilter = "";

function updateDockerFooter(status: DockerWorkspaceStatus | null): void {
  const btn = document.getElementById("footer-docker-btn");
  const dot = document.getElementById("footer-docker-dot");
  const label = document.getElementById("footer-docker-label");
  if (!btn || !dot || !label) return;

  if (!status) {
    btn.classList.add("hidden");
    btn.classList.remove("inline-flex");
    return;
  }

  const runningCount = status.containers.filter((c) => c.state === "running").length;
  const shouldShow =
    status.hasDockerfile || Boolean(status.composeFile) || runningCount > 0;
  btn.classList.toggle("hidden", !shouldShow);
  btn.classList.toggle("inline-flex", shouldShow);
  if (!shouldShow) return;

  if (!status.dockerAvailable || !status.daemonRunning) {
    dot.className = "h-1.5 w-1.5 shrink-0 rounded-full bg-[#e5a93c]";
    label.textContent = "Docker offline";
    btn.title = status.detail;
  } else if (runningCount > 0) {
    dot.className = "h-1.5 w-1.5 shrink-0 rounded-full bg-[#4cc38a]";
    label.textContent = `Docker (${runningCount})`;
    btn.title = `${runningCount} running container${runningCount === 1 ? "" : "s"} — Open Docker Engine`;
  } else {
    dot.className = "h-1.5 w-1.5 shrink-0 rounded-full bg-[#85858b]";
    label.textContent = "Docker";
    btn.title = "Open Docker Engine";
  }
}

function renderDockerPanel(): void {
  const listEl = document.getElementById("docker-container-list");
  const countEl = document.getElementById("docker-container-count");
  const composeBar = document.getElementById("docker-compose-bar");
  const composeLabel = document.getElementById("docker-compose-file-label");
  const banner = document.getElementById("docker-status-banner");
  if (!listEl) return;

  const status = dockerStatus;
  updateDockerFooter(status);

  if (!status) {
    if (countEl) countEl.textContent = "0 containers";
    composeBar?.classList.add("hidden");
    listEl.innerHTML = `<div class="rounded-lg border border-white/[0.08] bg-[#141415] p-4 text-xs text-[#85858b]">Checking Docker status...</div>`;
    return;
  }

  const runningCount = status.containers.filter((c) => c.state === "running").length;
  const dockerReady = status.dockerAvailable && status.daemonRunning;
  if (countEl) {
    const total = status.containers.length;
    countEl.textContent = dockerReady ? `${runningCount}/${total} running` : "Docker offline";
  }

  if (composeBar && composeLabel) {
    const canCompose = Boolean(status.composeFile) && dockerReady;
    composeBar.classList.toggle("hidden", !canCompose);
    composeBar.classList.toggle("flex", canCompose);
    if (status.composeFile) composeLabel.textContent = status.composeFile;
  }

  if (banner) {
    if (!status.dockerAvailable || !status.daemonRunning) {
      banner.textContent = status.detail;
      banner.classList.remove("hidden");
    } else {
      banner.classList.add("hidden");
    }
  }

  if (!status.dockerAvailable || !status.daemonRunning) {
    listEl.innerHTML = `<div class="rounded-lg border border-white/[0.08] bg-[#141415] p-4 text-xs leading-relaxed text-[#85858b]">${
      status.dockerAvailable
        ? "Docker daemon is not running. Start Docker Desktop or Colima, then click Refresh."
        : "Docker CLI is not available yet. Install Docker Desktop or Colima, then click Refresh."
    }</div>`;
    return;
  }

  const q = dockerFilter.toLowerCase();
  const visible = status.containers.filter(
    (c) =>
      !q ||
      c.name.toLowerCase().includes(q) ||
      c.image.toLowerCase().includes(q) ||
      c.id.toLowerCase().includes(q)
  );

  if (visible.length === 0) {
    listEl.innerHTML = `<div class="rounded-lg border border-white/[0.08] bg-[#141415] p-4 text-xs text-[#85858b]">${
      status.containers.length === 0
        ? "No Docker containers found."
        : "No containers match your filter."
    }</div>`;
    return;
  }

  listEl.innerHTML = "";
  for (const container of visible) {
    const isRunning = container.state === "running";
    const row = document.createElement("div");
    row.className =
      "flex flex-wrap items-center justify-between gap-3 rounded-lg border border-white/[0.08] bg-[#141415] px-3 py-2.5 transition-colors duration-150 hover:border-white/20";

    const info = document.createElement("div");
    info.className = "min-w-0 flex-1 space-y-0.5";
    info.innerHTML = `
      <div class="flex flex-wrap items-center gap-2">
        <span class="h-1.5 w-1.5 shrink-0 rounded-full ${isRunning ? "bg-[#4cc38a]" : "bg-[#85858b]"}"></span>
        <span class="truncate text-xs font-medium text-[#ededed]">${escapeHtml(container.name || container.id)}</span>
        <span class="rounded-md border border-white/[0.08] bg-[#19191b] px-1.5 py-0.5 font-mono text-[10px] text-[#a1a1a6]">${escapeHtml(container.image)}</span>
      </div>
      <div class="flex flex-wrap items-center gap-2 font-mono text-[10px] tabular-nums text-[#85858b]">
        <span>${escapeHtml(container.id.slice(0, 12))}</span>
        <span>·</span>
        <span>${escapeHtml(container.status || container.state)}</span>
        ${container.ports ? `<span>·</span><span class="truncate text-[#a1a1a6]">${escapeHtml(container.ports)}</span>` : ""}
      </div>
    `;

    const actions = document.createElement("div");
    actions.className = "flex shrink-0 flex-wrap items-center gap-1.5";

    const toggleBtn = document.createElement("button");
    toggleBtn.type = "button";
    toggleBtn.className = isRunning
      ? "btn-neutral h-7 rounded-lg px-2.5 text-[11px] font-medium"
      : "btn-primary h-7 rounded-lg px-2.5 text-[11px] font-medium";
    toggleBtn.textContent = isRunning ? "Stop" : "Start";
    toggleBtn.addEventListener("click", () => {
      void runContainerAction(container.id, isRunning ? "stop" : "start", toggleBtn);
    });

    const restartBtn = document.createElement("button");
    restartBtn.type = "button";
    restartBtn.className = "btn-neutral h-7 rounded-lg px-2 text-[11px] font-medium";
    restartBtn.textContent = "Restart";
    restartBtn.addEventListener("click", () => {
      void runContainerAction(container.id, "restart", restartBtn);
    });

    const logsBtn = document.createElement("button");
    logsBtn.type = "button";
    logsBtn.className = "btn-neutral h-7 rounded-lg px-2 text-[11px] font-medium";
    logsBtn.textContent = "Logs";
    logsBtn.title = "Stream container logs in Terminal";
    logsBtn.addEventListener("click", () => {
      void openTerminalAndRunCommand(`docker logs -f --tail 100 ${container.id}`);
    });

    actions.append(toggleBtn, restartBtn, logsBtn);

    if (isRunning) {
      const shellBtn = document.createElement("button");
      shellBtn.type = "button";
      shellBtn.className = "btn-neutral h-7 rounded-lg px-2 text-[11px] font-medium";
      shellBtn.textContent = "Shell";
      shellBtn.title = "Attach shell in Terminal";
      shellBtn.addEventListener("click", () => {
        void openTerminalAndRunCommand(`docker exec -it ${container.id} sh`);
      });
      actions.appendChild(shellBtn);
    }

    const rmBtn = document.createElement("button");
    rmBtn.type = "button";
    rmBtn.className = "btn-danger h-7 rounded-lg px-2 text-[11px] font-medium";
    rmBtn.textContent = "Remove";
    rmBtn.addEventListener("click", () => {
      void runContainerAction(container.id, "remove", rmBtn);
    });
    actions.appendChild(rmBtn);

    row.append(info, actions);
    listEl.appendChild(row);
  }
}

async function runContainerAction(
  id: string,
  action: "start" | "stop" | "restart" | "remove",
  btn: HTMLButtonElement
): Promise<void> {
  btn.disabled = true;
  try {
    const msg = await invoke<string>("docker_container_action", { id, action });
    showToast(msg);
    await loadDockerStatus();
  } catch (err) {
    showToast(String(err), true);
  } finally {
    btn.disabled = false;
  }
}

async function runComposeAction(
  action: "up" | "down" | "restart",
  btn: HTMLButtonElement
): Promise<void> {
  btn.disabled = true;
  try {
    const msg = await invoke<string>("docker_compose_action", { action });
    showToast(msg);
    await loadDockerStatus();
  } catch (err) {
    showToast(String(err), true);
  } finally {
    btn.disabled = false;
  }
}

export async function loadDockerStatus(): Promise<void> {
  try {
    dockerStatus = await invoke<DockerWorkspaceStatus>("docker_get_status");
    renderDockerPanel();
  } catch {
    dockerStatus = null;
    renderDockerPanel();
  }
}

export function setupDockerEvents(): void {
  document.getElementById("footer-docker-btn")?.addEventListener("click", () => {
    switchTab("docker");
    void loadDockerStatus();
  });

  document.getElementById("docker-refresh-btn")?.addEventListener("click", () => {
    void loadDockerStatus();
  });

  document.getElementById("docker-filter-input")?.addEventListener("input", (event) => {
    dockerFilter = ((event.target as HTMLInputElement).value || "").trim();
    renderDockerPanel();
  });

  document.getElementById("docker-compose-up-btn")?.addEventListener("click", (event) => {
    void runComposeAction("up", event.currentTarget as HTMLButtonElement);
  });

  document.getElementById("docker-compose-restart-btn")?.addEventListener("click", (event) => {
    void runComposeAction("restart", event.currentTarget as HTMLButtonElement);
  });

  document.getElementById("docker-compose-down-btn")?.addEventListener("click", (event) => {
    void runComposeAction("down", event.currentTarget as HTMLButtonElement);
  });
}
