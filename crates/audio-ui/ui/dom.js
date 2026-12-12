import { pct } from "./app_utils.js";
export { pct };

const { invoke: tauriInvoke } = window.__TAURI__.core;
let draggingSlider = false;
let lastToastKey = "";
let lastToastAt = 0;

export function showToast(message, kind = "error", durationMs = 4500) {
  const container = document.getElementById("toast-container");
  if (!container) return;
  const text = String(message || "Unknown error");
  const now = Date.now();
  if (text === lastToastKey && now - lastToastAt < 1500) return;
  lastToastKey = text;
  lastToastAt = now;

  const toast = document.createElement("div");
  toast.className = `toast toast-${kind}`;
  toast.textContent = text;
  toast.title = "Click to dismiss";
  const remove = () => {
    if (toast.isConnected) toast.remove();
  };
  toast.onclick = remove;
  container.append(toast);
  while (container.children.length > 3) {
    container.firstElementChild.remove();
  }
  setTimeout(remove, durationMs);
}

export function reportUiError(context, err, { silentToast = false } = {}) {
  const detail = err instanceof Error ? err.message : String(err);
  console.error(`${context} error:`, err);
  tauriInvoke("log_ui_error", { context, message: detail }).catch(() => {});
  if (!silentToast) {
    showToast(`${context}: ${detail}`, "error");
  }
}

export async function invokeAction(
  cmd,
  args = {},
  { onRefresh = null, context = cmd, silentToast = false, refreshOnError = true } = {}
) {
  try {
    const res = await tauriInvoke(cmd, args);
    if (onRefresh) await onRefresh(true);
    return { ok: true, value: res };
  } catch (err) {
    reportUiError(context, err, { silentToast });
    if (onRefresh && refreshOnError) {
      await onRefresh(true).catch(() => {});
    }
    return { ok: false, error: err };
  }
}

export function isSliderDragging() {
  return draggingSlider;
}

export function setSliderDragging(val) {
  draggingSlider = val;
}

export function isUserInteracting() {
  if (draggingSlider) return true;
  const active = document.activeElement;
  if (!active) return false;
  return (
    active.tagName === "SELECT" ||
    (active.tagName === "INPUT" && active.type === "text")
  );
}

let activeContextMenu = null;

export function closeContextMenu() {
  if (activeContextMenu) {
    activeContextMenu.remove();
    activeContextMenu = null;
  }
}

document.addEventListener("click", (e) => {
  if (activeContextMenu && !activeContextMenu.contains(e.target)) {
    closeContextMenu();
  }
});

document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") closeContextMenu();
});

window.addEventListener("blur", closeContextMenu);

export function openContextMenu(e, items) {
  e.preventDefault();
  e.stopPropagation();
  closeContextMenu();
  if (!items || items.length === 0) return;

  const menu = document.createElement("div");
  menu.className = "strip-context-menu";

  for (const item of items) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "strip-context-item";
    btn.textContent = item.label;
    btn.disabled = Boolean(item.disabled);
    if (!item.disabled && item.onClick) {
      btn.onclick = async () => {
        closeContextMenu();
        await item.onClick();
      };
    }
    menu.append(btn);
  }

  document.body.appendChild(menu);
  const rect = menu.getBoundingClientRect();
  const left = Math.min(e.clientX, Math.max(4, window.innerWidth - rect.width - 8));
  const top = Math.min(e.clientY, Math.max(4, window.innerHeight - rect.height - 8));
  menu.style.left = `${left}px`;
  menu.style.top = `${top}px`;
  activeContextMenu = menu;
}

export function openEndpointContextMenu(e, ep, invoke, onRefresh) {
  if (!ep) return;
  openContextMenu(e, [
    {
      label: "⚙️ Windows Sound Properties",
      onClick: () => invokeAction("open_sound_properties", { endpointId: ep.id }),
    },
    {
      label: "👁️ Hide",
      onClick: () =>
        invokeAction(
          "set_endpoint_allowed",
          { endpointId: ep.id, allowed: false },
          { onRefresh }
        ),
    },
  ]);
}

export function syncMuteIconButton(btn, muted, disabled = false, unmutedIcon = "🔊") {
  btn.classList.toggle("muted", Boolean(muted));
  btn.textContent = muted ? "🔇" : unmutedIcon;
  btn.title = muted ? "Unmute" : "Mute";
  btn.disabled = Boolean(disabled);
}

export function createEndpointRoleControls(getEp, onRefresh) {
  const muteBtn = document.createElement("button");
  muteBtn.className = "btn-icon-mute";
  muteBtn.onclick = () => {
    const ep = getEp();
    if (!ep || ep.is_connected === false) return;
    invokeAction(
      "set_endpoint_mute",
      { flow: ep.flow, endpointId: ep.id, muted: !ep.muted },
      { onRefresh }
    );
  };

  const defaultBtn = document.createElement("button");
  defaultBtn.className = "btn-role btn-role-default";
  defaultBtn.textContent = "Default";
  defaultBtn.title = "Set as OS Default device (Multimedia & Console)";
  defaultBtn.onclick = () => {
    const ep = getEp();
    if (!ep || ep.is_connected === false || ep.is_default_multimedia) return;
    invokeAction(
      "set_default_endpoint",
      { endpointId: ep.id, role: "Multimedia" },
      { onRefresh }
    );
  };

  const commsBtn = document.createElement("button");
  commsBtn.className = "btn-role btn-role-comms";
  commsBtn.textContent = "Comms";
  commsBtn.title = "Set as OS Communications Default device";
  commsBtn.onclick = () => {
    const ep = getEp();
    if (!ep || ep.is_connected === false || ep.is_default_communications) return;
    invokeAction(
      "set_default_endpoint",
      { endpointId: ep.id, role: "Communications" },
      { onRefresh }
    );
  };

  return { muteBtn, defaultBtn, commsBtn };
}

export function syncEndpointRoleControls(container, ep) {
  const disconnected = ep.is_connected === false;
  const defaultBtn = container.querySelector(".btn-role-default");
  if (defaultBtn) {
    defaultBtn.classList.toggle("active", Boolean(ep.is_default_multimedia));
    defaultBtn.disabled = disconnected;
  }
  const commsBtn = container.querySelector(".btn-role-comms");
  if (commsBtn) {
    commsBtn.classList.toggle("active", Boolean(ep.is_default_communications));
    commsBtn.disabled = disconnected;
  }
  const muteBtn = container.querySelector(".btn-icon-mute");
  if (muteBtn) {
    syncMuteIconButton(muteBtn, ep.muted, disconnected, "🔊");
  }
}

export function createMeterSlider() {
  const wrap = document.createElement("div");
  wrap.className = "slider-meter-wrap";
  const rail = document.createElement("div");
  rail.className = "slider-rail";
  const volFill = document.createElement("div");
  volFill.className = "slider-vol-fill";
  const meterFill = document.createElement("div");
  meterFill.className = "slider-peak-fill";
  rail.append(volFill, meterFill);
  const slider = document.createElement("input");
  slider.type = "range";
  slider.min = "0";
  slider.max = "100";
  wrap.append(rail, slider);
  return { wrap, slider, volFill, meterFill };
}

export function computeWheelSliderValue(currentPct, deltaY, shiftKey = false) {
  if (!Number.isFinite(deltaY) || deltaY === 0) return currentPct;
  const step = shiftKey ? 2 : 5;
  const delta = deltaY < 0 ? step : -step;
  return Math.max(0, Math.min(100, Math.round(currentPct) + delta));
}

export function bindMeterSlider({
  slider,
  volFill,
  meterFill,
  label,
  getPeakScale,
  onInput,
  onChange,
}) {
  let wheelFinalizeTimer = null;

  const updateVisuals = (pctStr, v) => {
    if (label) label.textContent = `${pctStr}%`;
    if (volFill) volFill.style.width = `${pctStr}%`;
    if (meterFill) {
      meterFill.dataset.peakScale = getPeakScale ? getPeakScale(v) : String(v);
    }
  };

  slider.onpointerdown = () => setSliderDragging(true);
  slider.onpointerup = () => setSliderDragging(false);
  slider.onpointercancel = () => setSliderDragging(false);
  slider.oninput = async (e) => {
    const v = Number(e.target.value) / 100;
    updateVisuals(e.target.value, v);
    if (onInput) await onInput(v, e);
  };
  if (onChange) {
    slider.onchange = async (e) => {
      setSliderDragging(false);
      const v = Number(e.target.value) / 100;
      await onChange(v, e);
    };
  }

  slider.addEventListener(
    "wheel",
    async (e) => {
      if (slider.disabled) return;
      e.preventDefault();
      e.stopPropagation();
      const nextPct = computeWheelSliderValue(Number(slider.value), e.deltaY, e.shiftKey);
      if (nextPct === Number(slider.value)) return;
      const v = nextPct / 100;
      slider.value = String(nextPct);
      updateVisuals(String(nextPct), v);
      setSliderDragging(true);
      if (onInput) await onInput(v, e);

      if (wheelFinalizeTimer) clearTimeout(wheelFinalizeTimer);
      wheelFinalizeTimer = setTimeout(async () => {
        wheelFinalizeTimer = null;
        setSliderDragging(false);
        if (onChange) await onChange(v, e);
      }, 180);
    },
    { passive: false }
  );

  slider.ondblclick = async (e) => {
    if (slider.disabled) return;
    if (wheelFinalizeTimer) {
      clearTimeout(wheelFinalizeTimer);
      wheelFinalizeTimer = null;
    }
    setSliderDragging(false);
    slider.value = "100";
    updateVisuals("100", 1.0);
    if (onChange) {
      await onChange(1.0, e);
    } else if (onInput) {
      await onInput(1.0, e);
    }
  };
}

const PREF_ACTIVE_TAB = "winsounddeck.ui.active_tab";

export function loadPref(key, fallback = null) {
  try {
    const raw = window.localStorage.getItem(key);
    return raw === null ? fallback : raw;
  } catch {
    return fallback;
  }
}

export function savePref(key, value) {
  try {
    window.localStorage.setItem(key, String(value));
  } catch {
    // Ignore storage quota / privacy errors
  }
}

export function loadBoolPref(key, fallback = false) {
  const raw = loadPref(key, null);
  return raw === null ? fallback : raw === "true";
}

export function saveBoolPref(key, value) {
  savePref(key, Boolean(value));
}

export function setupTabs(onTabChange) {
  const buttons = Array.from(document.querySelectorAll(".tab-btn"));
  const panels = Array.from(document.querySelectorAll(".tab-panel"));

  const activateTab = (tab) => {
    const valid = buttons.some((b) => b.dataset.tab === tab) ? tab : "apps";
    for (const b of buttons) {
      const selected = b.dataset.tab === valid;
      b.classList.toggle("active", selected);
      b.setAttribute("aria-selected", String(selected));
    }
    for (const p of panels) {
      p.classList.toggle("active", p.id === `tab-${valid}`);
    }
    if (onTabChange) onTabChange(valid);
    return valid;
  };

  const savedTab = loadPref(PREF_ACTIVE_TAB, "apps");
  activateTab(savedTab);

  for (const btn of buttons) {
    btn.onclick = () => {
      const active = activateTab(btn.dataset.tab);
      savePref(PREF_ACTIVE_TAB, active);
    };
  }
}

/**
 * Reconciles a container's children against `items` by stable string key,
 * preserving existing DOM elements (sliders, scroll, focus) in-place.
 */
export function syncKeyedList(container, items, keyFn, emptyText, createFn, updateFn) {
  if (!items || items.length === 0) {
    if (!container.querySelector(".empty-note")) {
      container.innerHTML = `<span class="empty-note">${emptyText}</span>`;
    }
    return;
  }

  const emptyEl = container.querySelector(".empty-note");
  if (emptyEl) emptyEl.remove();

  const existingByKey = new Map();
  for (const child of Array.from(container.children)) {
    if (child.dataset && child.dataset.key) {
      existingByKey.set(child.dataset.key, child);
    }
  }

  const desiredKeys = new Set();
  const orderedNodes = [];

  for (const item of items) {
    const key = keyFn(item);
    desiredKeys.add(key);
    let node = existingByKey.get(key);
    if (!node) {
      node = createFn(item);
      node.dataset.key = key;
    }
    updateFn(node, item);
    orderedNodes.push(node);
  }

  for (const [key, node] of existingByKey.entries()) {
    if (!desiredKeys.has(key)) {
      node.remove();
    }
  }

  orderedNodes.forEach((node, idx) => {
    const currentAtIdx = container.children[idx];
    if (currentAtIdx !== node) {
      container.insertBefore(node, currentAtIdx || null);
    }
  });
}
