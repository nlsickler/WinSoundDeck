import {
  bindMeterSlider,
  createEndpointRoleControls,
  createMeterSlider,
  isSliderDragging,
  openEndpointContextMenu,
  pct,
  reportUiError,
  syncEndpointRoleControls,
  syncKeyedList,
} from "./dom.js";

const { invoke } = window.__TAURI__.core;

function buildEndpointCard(onRefresh) {
  const card = document.createElement("div");
  card.className = "card";

  const header = document.createElement("div");
  header.className = "card-header";
  const title = document.createElement("span");
  title.className = "card-title";
  const meta = document.createElement("div");
  meta.className = "card-meta";
  const { muteBtn, defaultBtn, commsBtn } = createEndpointRoleControls(
    () => card._item,
    onRefresh
  );
  meta.append(defaultBtn, commsBtn);
  header.append(title, meta);

  const row = document.createElement("div");
  row.className = "controls-row";
  const { wrap: sliderWrap, slider, volFill, meterFill } = createMeterSlider();
  const label = document.createElement("span");
  label.className = "vol-label";
  row.append(muteBtn, sliderWrap, label);

  card.append(header, row);

  bindMeterSlider({
    slider,
    volFill,
    meterFill,
    label,
    getPeakScale: (v) => (card._item?.muted ? "0" : String(v)),
    onInput: async (v) => {
      const ep = card._item;
      try {
        await invoke("set_endpoint_volume", {
          flow: ep.flow,
          endpointId: ep.id,
          volume: v,
        });
      } catch (err) {
        reportUiError("set_endpoint_volume", err, { silentToast: true });
      }
    },
  });

  card.oncontextmenu = (e) => openEndpointContextMenu(e, card._item, invoke, onRefresh);

  return card;
}

function updateEndpointCard(card, ep) {
  card._item = ep;
  const disconnected = ep.is_connected === false;
  card.classList.toggle("inactive-card", disconnected);
  const meterFill = card.querySelector(".slider-peak-fill");
  if (meterFill) {
    meterFill.dataset.peakEndpoint = disconnected ? "" : ep.id;
    meterFill.dataset.peakScale = disconnected || ep.muted ? "0" : String(ep.volume);
    if (disconnected || ep.muted) meterFill.style.width = "0%";
  }
  card.querySelector(".card-title").textContent = disconnected
    ? `${ep.friendly_name} (Offline)`
    : ep.friendly_name;

  syncEndpointRoleControls(card, ep);

  const pctVal = pct(ep.volume);
  const slider = card.querySelector('input[type="range"]');
  const volFill = card.querySelector(".slider-vol-fill");
  slider.disabled = disconnected;
  if (!isSliderDragging() && Number(slider.value) !== pctVal) {
    slider.value = String(pctVal);
  }
  if (volFill) volFill.style.width = disconnected ? "0%" : `${slider.value}%`;
  card.querySelector(".vol-label").textContent = disconnected ? "--" : `${pctVal}%`;
}

export function renderSystemTab(endpoints, includeDisconnected, onRefresh) {
  const visible = endpoints.filter(
    (e) => e.is_allowed && (includeDisconnected || e.is_connected)
  );
  const outputs = visible.filter((e) => e.flow === "Render");
  const inputs = visible.filter((e) => e.flow === "Capture");
  syncKeyedList(
    document.getElementById("outputs-list"),
    outputs,
    (ep) => `Render:${ep.id}`,
    "No active output devices.",
    () => buildEndpointCard(onRefresh),
    updateEndpointCard
  );
  syncKeyedList(
    document.getElementById("inputs-list"),
    inputs,
    (ep) => `Capture:${ep.id}`,
    "No active input devices.",
    () => buildEndpointCard(onRefresh),
    updateEndpointCard
  );
}
