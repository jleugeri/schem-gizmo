// The editor's views: the pieces of its page that a host mounts (editor/schem.js). The ids in
// them are the editor's own; it finds them with `$` (editor/host.js) whether mounted or not.

export const CANVAS = `
<header class="topbar">
  <div class="menu-wrap edit-only">
    <button type="button" class="tb-btn" id="btnFileMenu" title="File: new, open, save, import, export"><svg class="tb-svg" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/></svg>File ▾</button>
    <div class="dropdown-menu hidden" id="fileMenu">
      <button type="button" class="dropdown-item" id="btnNewSchem">New Blank Schematic</button>
      <button type="button" class="dropdown-item" id="btnSave">
        <span class="dropdown-item-col">
          <span>Save Schematic &amp; Export SVG</span>
          <span class="dropdown-sub">Saves layout, netlist &amp; probes (.schematic.json) + SVG</span>
        </span>
      </button>
      <div class="dropdown-divider"></div>
      <div class="dropdown-section-hdr">Open Saved Schematic</div>
      <div id="fileOpenList"></div>
      <button type="button" class="dropdown-item" id="btnOpenLocalSchem">Open Local Schematic (.json)…</button>
      <input type="file" id="schemFileInput" class="hidden" accept=".json">
      <div class="dropdown-divider"></div>
      <button type="button" class="dropdown-item" id="btnImportSch">Import Netlist (.sp / .cir / .sch)…</button>
      <button type="button" class="dropdown-item" id="btnExportSpice">Export SPICE Netlist (.sp)…</button>
    </div>
  </div>
  <span id="schemTitleLabel" class="schem-title-pill">Untitled</span>
  <span id="previewCaption" class="preview-caption hidden"></span>
  <div class="sep edit-only"></div>

  <input type="file" id="schFileInput" class="hidden" accept=".sch,.sp,.cir,.spice,.net">
  <div class="add-wrap edit-only">
    <button type="button" class="tb-btn" id="btnAddMenu" title="Add a component or block"><svg class="tb-svg" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 5v14M5 12h14"/></svg>Add ▾</button>
    <div class="palette-popover hidden" id="addPalette"></div>
  </div>
  <button type="button" class="tb-btn edit-only" id="btnWireMode" title="Wire (W): click pins or nets to connect them"><svg class="tb-svg" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="5" cy="18" r="2"/><circle cx="19" cy="6" r="2"/><path d="M7 18h5V6h5"/></svg>Wire</button>
  <div class="sep edit-only"></div>

  <button type="button" class="tb-btn edit-only" id="btnAutoPlace" title="Place and route everything that is not locked"><svg class="tb-svg" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 21l10-10"/><path d="M15 3v3M15 12v3M10.5 7.5h-2M21.5 7.5h-2M18.5 4l-1.5 1.5M18.5 11l-1.5-1.5M11.5 4l1.5 1.5"/></svg>Auto-place</button>
  <button type="button" class="icon-btn edit-only" id="btnUndo" title="Undo (Cmd/Ctrl+Z)" aria-label="Undo" disabled>
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 14L4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 0 11H11"/></svg>
  </button>
  <button type="button" class="icon-btn edit-only" id="btnRedo" title="Redo (Cmd/Ctrl+Shift+Z)" aria-label="Redo" disabled>
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M15 14l5-5-5-5"/><path d="M20 9H9.5a5.5 5.5 0 0 0 0 11H13"/></svg>
  </button>
  <div class="sep edit-only"></div>

  <button type="button" class="icon-btn edit-only" id="btnToggleHops" aria-label="Crossings as hops"><svg class="tb-svg" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 13h5a4 4 0 0 1 8 0h5M12 3v18"/></svg></button>
  <button type="button" class="icon-btn active edit-only" id="btnToggleRails" aria-label="Align supplies"><svg class="tb-svg" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 6h18M7 6v6M17 6v6M4 12h6M14 12h6M5 15h4M15 15h4M6 18h2M16 18h2"/></svg></button>
  <button type="button" class="icon-btn active edit-only" id="btnTogglePortSymbols" aria-label="Port symbols"><svg class="tb-svg" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 7h10l5 5-5 5H3z"/></svg></button>
  <button type="button" class="icon-btn edit-only" id="btnProbeVis" aria-label="Show all probes"><svg class="tb-svg" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 12s3.5-6 10-6 10 6 10 6-3.5 6-10 6S2 12 2 12z"/><circle cx="12" cy="12" r="2.5"/></svg></button>
  <button type="button" class="icon-btn active edit-only" id="btnToggleGrid" title="Grid" aria-label="Grid"><svg class="tb-svg" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 4h16v16H4zM4 10h16M4 16h16M10 4v16M16 4v16"/></svg></button>

  <div class="spacer"></div>
  <button type="button" class="tb-btn" id="btnOpenStudio" title="Open this schematic in Gizmo Studio, as a figure with a slider per probe"><svg class="tb-svg" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5"/></svg>Studio</button>
  <button type="button" class="tb-btn" id="btnPreviewMode" title="Preview (P): a clean view with live signal controls"><svg class="tb-svg" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M7 4l12 8-12 8z"/></svg>Preview</button>
  <button type="button" id="btnNote" class="tb-btn hidden" title="Annotate (N): click a spot to pin a note (for Claude, or as an explanation)"><svg class="tb-svg" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 5h16v11H10l-6 4z"/></svg>Annotate</button>
  <span id="liveBadge" class="badge ok hidden" title="Shared with the MCP session: changes from Claude appear here">live</span>
  <span id="issuesBadge" class="badge ok edit-only" title="Layout issues (click to list)" style="cursor:pointer">no issues</span>
  <span id="routeBadge" class="badge ok edit-only">0 crossings</span>
</header>
<section class="stage-col">
  <div class="stage-viewport" id="stageViewport">
    <svg id="infiniteGridSvg" class="infinite-grid-svg" aria-hidden="true">
      <defs>
        <pattern id="gridMinorPat" width="30" height="30" patternUnits="userSpaceOnUse">
          <path d="M 30 0 L 0 0 0 30" fill="none" stroke="#f1f5f9" stroke-width="0.9"/>
        </pattern>
        <pattern id="gridMajorPat" width="60" height="60" patternUnits="userSpaceOnUse">
          <rect width="60" height="60" fill="url(#gridMinorPat)"/>
          <path d="M 60 0 L 0 0 0 60" fill="none" stroke="#e2e8f0" stroke-width="1"/>
        </pattern>
      </defs>
      <rect width="100%" height="100%" fill="url(#gridMajorPat)"/>
    </svg>
    <div class="infinite-stage-layer" id="svgHost">
      <div class="muted" style="padding:20px">Loading schematic…</div>
    </div>
    <div class="mode-pill hidden" id="modePill"></div>
    <div class="signal-panel hidden" id="signalPanel"></div>
    <div class="zoom-controls">
      <button type="button" class="sm icon-btn" id="btnZoomOut" title="Zoom out" aria-label="Zoom out">
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><line x1="5" y1="12" x2="19" y2="12"/></svg>
      </button>
      <button type="button" class="sm zoom-pct-btn" id="zoomLabel" title="Reset zoom &amp; fit">100%</button>
      <button type="button" class="sm icon-btn" id="btnZoomIn" title="Zoom in" aria-label="Zoom in">
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/></svg>
      </button>
      <button type="button" class="sm icon-btn" id="btnZoomFit" title="Fit schematic to view" aria-label="Fit to view">
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M15 3h6v6M9 21H3v-6M21 3l-7 7M3 21l7-7"/></svg>
      </button>
    </div>
  </div>

  <div class="stage-footer">
    <span id="selFooter">Selected: none</span>
    <div class="spacer"></div>
    <span id="coordFooter" style="font-family:var(--mono);margin-right:14px"></span>
    <span id="gridFooter">grid: half-cell (2×2 staggered)</span>
  </div>
</section>
`;

export const SELECTION = `
<div class="section" id="emptyInspector">
  <div class="section-title"><span>Selection</span></div>
  <div class="muted">Click any component, wire, or pin on the schematic to inspect it and add probes.</div>
  <div id="issuesList" style="margin-top:12px"></div>
  <div id="notesList" style="margin-top:12px"></div>
</div>
<div class="section hidden" id="multiInspector">
  <div class="section-title">
    <span>Multiple Objects Selected</span>
    <span id="multiTag" class="pill warn">0</span>
  </div>
  <div class="multi-banner">Multiple overlapping objects are selected. Select a single object from the list below (or from the Nets / Components lists in the sidebar) to inspect or edit it.</div>
  <div id="multiList"></div>
</div>
<div class="section hidden" id="compInspector">
  <div class="section-title">
    <span id="compInspectorTitle">Component</span>
    <span id="compTag" class="pill">none</span>
  </div>
  <div class="row" style="margin-bottom:8px">
    <button type="button" class="sm" id="btnRotate">Rotate 90° (R)</button>
    <button type="button" class="sm" id="btnFlip">Flip (F)</button>
    <button type="button" class="sm" id="btnDupComp">Duplicate (D)</button>
    <button type="button" class="sm danger" id="btnDelComp">Delete</button>
    <button type="button" class="sm" id="btnResetLabelPos">Reset Label Pos</button>
  </div>
  <div class="prop-grid">
    <span class="prop-label">ID</span>
    <div class="row">
      <input type="text" id="compIdInput" style="flex:1;font-family:var(--mono)">
      <button type="button" class="sm" id="btnRenameComp">Rename</button>
    </div>

    <span class="prop-label">Grid (x,y)</span>
    <span id="compCoords" style="font-family:var(--mono)">0, 0</span>

    <span class="prop-label">KaTeX label</span>
    <div class="row">
      <input type="text" id="compLabelTex" style="flex:1;font-family:var(--mono)">
      <button type="button" class="sm" id="btnApplyLabel">Set</button>
    </div>

    <span class="prop-label" id="portSideLbl">Port side</span>
    <select id="portSideSelect">
      <option value="free">Free</option>
      <option value="left">Left</option>
      <option value="right">Right</option>
      <option value="top">Top</option>
      <option value="bottom">Bottom</option>
    </select>

    <span class="prop-label" id="portDirLbl">Direction</span>
    <select id="portDirSelect">
      <option value="none">Neither (circle)</option>
      <option value="input">Input (pentagon)</option>
      <option value="output">Output (diamond)</option>
    </select>

    <span class="prop-label">Pins</span>
    <div class="row" id="compPinButtons"></div>

    <span class="prop-label hidden" id="compPortNetLbl">Connected net</span>
    <div class="row hidden" id="compPortNetCell"></div>
  </div>
  <div id="compParamsBox" style="margin-top:9px;padding-top:8px;border-top:1px solid var(--border)">
    <div class="prop-label" style="margin-bottom:5px">Parameters (W, L, value, model)</div>
    <div id="compParamsList" style="margin-bottom:6px"></div>
    <div class="row">
      <input type="text" id="paramKeyInput" placeholder="key (e.g. W)" style="width:82px;font-family:var(--mono)">
      <input type="text" id="paramValInput" placeholder="val (e.g. 2u)" style="flex:1;min-width:60px;font-family:var(--mono)">
      <button type="button" class="sm" id="btnAddParam">Set</button>
    </div>
  </div>
  <div id="blockPinsBox" class="hidden" style="margin-top:9px;padding-top:8px;border-top:1px solid var(--border)">
    <div class="prop-label" style="margin-bottom:5px">Contents</div>
    <div class="row" style="gap:6px;margin-bottom:6px;flex-wrap:wrap">
      <button type="button" class="sm" id="btnModuleExpand" title="Show the contents in place inside a dashed frame (double-click the module)">Expand</button>
      <button type="button" class="sm" id="btnModuleFit" title="Shrink the frame around its contents">Fit frame</button>
      <button type="button" class="sm" id="btnModuleAutoplace" title="Auto-place the contents on their own; ports stay on their sides">Auto-place inside</button>
    </div>
    <div class="muted" id="moduleInfo" style="font-size:11px;margin-bottom:8px"></div>
    <div class="prop-label" style="margin-bottom:5px">Block Pins</div>
    <div id="blockPinsList" style="margin-bottom:6px"></div>
    <div class="row">
      <input type="text" id="bpNameInput" placeholder="pin name" style="flex:1;min-width:70px;font-family:var(--mono)">
      <select id="bpSideSelect">
        <option value="left">Left</option>
        <option value="right">Right</option>
        <option value="top">Top</option>
        <option value="bottom">Bottom</option>
      </select>
      <button type="button" class="sm" id="btnAddBlockPin">+ Pin</button>
    </div>
  </div>
  <div id="compProbeBox" style="margin-top:9px;padding-top:8px;border-top:1px solid var(--border)">
    <div class="prop-label" style="margin-bottom:5px">Probe component / states</div>
    <div class="row" id="compProbeButtons"></div>
  </div>
</div>
<div class="section hidden" id="netInspector">
  <div class="section-title">
    <span>Net</span>
    <span id="netTag" class="pill">none</span>
  </div>
  <div class="row" style="margin-bottom:8px">
    <button type="button" class="sm" id="btnClearWaypoints">Clear Waypoints</button>
    <button type="button" class="sm" id="btnToggleBus">Toggle Bus</button>
    <button type="button" class="sm" id="btnProbeNetVoltage">+ Probe Voltage</button>
  </div>
  <div class="row" style="margin-bottom:4px;align-items:center;gap:6px">
    <span class="prop-label" style="margin:0">Drawing</span>
    <select id="netDrawSelect" title="auto: the optimizer may cut this net into labelled parts · drawn: always one wire · virtual: labels only, no wires">
      <option value="auto">Auto (optimizer may cut)</option>
      <option value="drawn">Drawn (locked)</option>
      <option value="virtual">Virtual (labels only)</option>
    </select>
  </div>
  <div class="muted" id="netDrawInfo" style="margin-bottom:8px;font-size:11px"></div>
  <div class="muted" style="margin-bottom:8px;font-size:11px">Drag any segment of a wire to pin a waypoint; double-click a waypoint dot to remove it.</div>
  <div class="prop-grid" style="margin-bottom:8px">
    <span class="prop-label">Name</span>
    <div class="row">
      <input type="text" id="netNameInput" style="flex:1;font-family:var(--mono)">
      <button type="button" class="sm" id="btnRenameNet">Rename</button>
    </div>
    <span class="prop-label">Bus width</span>
    <div class="row">
      <input type="number" id="busWidthInput" min="2" max="128" placeholder="optional" style="width:74px">
      <button type="button" class="sm" id="btnSetBusWidth">Apply</button>
    </div>
  </div>
  <div class="prop-label" style="margin-bottom:4px">Connected pins</div>
  <div id="netPinsList" class="row"></div>
</div>
<div class="section hidden" id="pinInspector">
  <div class="section-title">
    <span>Pin</span>
    <span id="pinTag" class="pill">none</span>
  </div>
  <div class="prop-grid" style="margin-bottom:8px">
    <span class="prop-label">Component</span>
    <button type="button" class="sm" id="btnPinJumpComp" style="justify-self:start"></button>
    <span class="prop-label">Connected net</span>
    <div class="row">
      <div id="pinNetCell" class="row"></div>
      <button type="button" class="sm danger hidden" id="btnDisconnectPin">Disconnect</button>
    </div>
  </div>
  <div class="row" id="pinProbeButtons">
    <button type="button" class="sm" id="btnProbePinCurrent">+ Probe Pin Current</button>
    <button type="button" class="sm" id="btnProbePinNetVoltage">+ Probe Net Voltage</button>
  </div>
</div>
`;

export const PROBES = `
<div class="section">
  <div class="section-title">
    <span>Probes (<span id="probeCount">0</span>)</span>
  </div>
  <div id="probesList"></div>
</div>
`;

export const NETS = `
<div class="section">
  <div class="section-title" id="netsSectionTitle" style="position:relative">
    <span>Nets (<span id="netCount">0</span>)</span>
    <button type="button" class="sm" id="btnOptimizer" title="Placement and net-cut optimizer weights (also: right-click here)">⚙ Optimizer</button>
    <div class="dropdown-menu hidden" id="optimizerMenu" style="left:auto;right:0;min-width:250px;padding:10px;text-transform:none;letter-spacing:normal;font-weight:400">
      <div class="prop-label" style="margin-bottom:6px">Net-cut optimizer</div>
      <div class="muted" style="font-size:11px;margin-bottom:8px">Auto nets are cut into labelled parts when that lowers
        crossing·crossings + cut·breaks + length·cells + bend·bends by more than min gain.</div>
      <label style="display:flex;gap:6px;align-items:center;font-size:12px;margin-bottom:6px"><input type="checkbox" id="cwAuto"> Cut during auto-place</label>
      <div class="prop-grid" id="cwGrid"></div>
      <div class="prop-label" style="margin:10px 0 6px">Auto-placement penalties</div>
      <div class="prop-grid" id="pwGrid" style="max-height:220px;overflow:auto"></div>
      <div class="row" style="margin-top:8px;gap:6px">
        <button type="button" class="sm" id="btnPwReset" title="Restore the tuned default placement penalties">Reset placement</button>
      </div>
      <div class="row" style="margin-top:8px;gap:6px">
        <button type="button" class="sm" id="btnCwApply">Apply</button>
        <button type="button" class="sm" id="btnCutNow" title="Apply the weights and re-run the optimizer on every auto net">Cut nets now</button>
      </div>
    </div>
  </div>
  <div id="netsList"></div>
</div>
`;

export const COMPONENTS = `
<div class="section">
  <div class="section-title"><span>Components (<span id="compCount">0</span>)</span></div>
  <div id="compsList"></div>
</div>
`;

export const OVERLAY = `
<div class="modal-backdrop hidden" id="noteModal">
  <div class="modal-card" style="width:min(440px,92vw)">
    <div class="section-title" style="margin:0"><span id="noteTitle">Note for Claude</span></div>
    <textarea id="noteText" rows="4" placeholder="Your question or remark…"
      style="font:inherit;font-size:13px;padding:8px;border-radius:6px;border:1px solid var(--border-strong);background:var(--surface);color:var(--ink);resize:vertical"></textarea>
    <div class="row" style="justify-content:space-between;align-items:center">
      <span style="font-size:11px;color:var(--muted, #64748b)">Enter to send · Shift+Enter new line · Esc to cancel</span>
      <span class="row" style="gap:6px">
        <button type="button" class="sm" id="btnNoteCancel">Cancel</button>
        <button type="button" class="sm primary" id="btnNoteSave">Send</button>
      </span>
    </div>
  </div>
</div>

<div class="modal-backdrop hidden" id="spiceModal">
  <div class="modal-card">
    <div class="section-title" style="margin:0">
      <span>Exported SPICE Netlist</span>
      <button type="button" class="sm" id="btnCloseSpice">Close</button>
    </div>
    <pre class="modal-pre" id="spicePre"></pre>
    <div class="row" style="justify-content:flex-end">
      <button type="button" class="sm" id="btnCopySpice">Copy</button>
      <button type="button" class="sm primary" id="btnDownloadSpice">Download .sp</button>
    </div>
  </div>
</div>

<div class="toast" id="toast"></div>
`;
