pub const APP_CSS: &str = r#"
* {
    background-image: none;
    box-shadow: none;
    text-shadow: none;
    outline-width: 0;
}

window, .app-root {
    background-color: rgba(0, 0, 0, 0.88);
    color: #d4d4d8;
    font-family: "Inter", "Cantarell", "Noto Sans", system-ui, sans-serif;
    font-size: 13px;
}

button {
    background-color: transparent;
    border: none;
    padding: 0;
    min-width: 0;
    min-height: 0;
    color: #d4d4d8;
}

.tab-bar {
    padding: 8px 8px 2px 8px;
    background-color: transparent;
}

.tab-pill {
    background-color: rgba(255, 255, 255, 0.03);
    border-radius: 10px;
    padding: 5px 10px;
    color: #a1a1aa;
}

.tab-pill:hover {
    background-color: rgba(255, 255, 255, 0.08);
    color: #f4f4f5;
}

.tab-pill-active {
    background-color: rgba(255, 255, 255, 0.11);
    border-radius: 10px;
    padding: 5px 10px;
    color: #f4f4f5;
    font-weight: 500;
}

.panel {
    background-color: rgba(9, 9, 11, 0.52);
    border-radius: 6px;
}

.panel-rounded {
    background-color: rgba(9, 9, 11, 0.52);
    border-radius: 16px;
}

.sidebar-section-label {
    color: #a1a1aa;
    font-size: 12px;
    font-weight: 500;
    padding: 10px 4px 4px 4px;
}

.sidebar-home {
    background-color: rgba(255, 255, 255, 0.05);
    border-radius: 12px;
    padding: 8px 14px;
    color: #e4e4e7;
}

.sidebar-home:hover {
    background-color: rgba(255, 255, 255, 0.10);
    color: #ffffff;
}

.sidebar-home-active {
    background-color: rgba(255, 255, 255, 0.10);
    border-radius: 999px;
    padding: 8px 14px;
    color: #ffffff;
    font-weight: 500;
}

.group-item {
    background-color: rgba(255, 255, 255, 0.05);
    border-radius: 4px;
    padding: 8px 14px;
    color: #d4d4d8;
}

.group-item:hover {
    background-color: rgba(255, 255, 255, 0.10);
    color: #ffffff;
}

.group-item-first {
    border-top-left-radius: 14px;
    border-top-right-radius: 14px;
}

.group-item-last {
    border-bottom-left-radius: 14px;
    border-bottom-right-radius: 14px;
}

.group-item-active {
    background-color: rgba(255, 255, 255, 0.12);
    border-radius: 999px;
    padding: 8px 14px;
    color: #ffffff;
    font-weight: 500;
}

.tree-shell {
    background-color: rgba(9, 9, 11, 0.52);
    border-radius: 16px;
    padding: 8px;
}

.tree-item {
    background-color: transparent;
    border: 1px solid transparent;
    border-radius: 8px;
    padding: 5px 8px;
    color: #d4d4d8;
}

.tree-item:hover {
    background-color: rgba(255, 255, 255, 0.06);
    color: #f4f4f5;
}

.tree-item-active {
    background-color: rgba(255, 255, 255, 0.09);
    border: 1px solid rgba(255, 255, 255, 0.09);
    border-left: 2px solid #38bdf8;
    border-radius: 8px;
    padding: 5px 8px;
    color: #ffffff;
    font-weight: 500;
}

.tb-left {
    background-color: rgba(9, 9, 11, 0.52);
    border-radius: 16px 4px 4px 4px;
    padding: 5px 6px;
}

.tb-center {
    background-color: rgba(9, 9, 11, 0.52);
    border-radius: 4px;
    padding: 5px 8px;
}

.tb-right {
    background-color: rgba(9, 9, 11, 0.52);
    border-radius: 4px 16px 4px 4px;
    padding: 5px 6px;
}

.tb-search {
    background-color: rgba(9, 9, 11, 0.52);
    border-radius: 4px;
    padding: 5px 8px;
}

.icon-btn {
    background-color: transparent;
    border-radius: 8px;
    padding: 6px;
    color: #a1a1aa;
}

.icon-btn:hover {
    background-color: rgba(255, 255, 255, 0.09);
    color: #ffffff;
}

.icon-btn-active {
    background-color: rgba(255, 255, 255, 0.14);
    border-radius: 8px;
    padding: 6px;
    color: #ffffff;
}

.icon-btn-round {
    background-color: rgba(255, 255, 255, 0.05);
    border-radius: 999px;
    padding: 6px;
    color: #d4d4d8;
}

.icon-btn-round:hover {
    background-color: rgba(255, 255, 255, 0.12);
    color: #ffffff;
}

.crumb-btn {
    background-color: rgba(255, 255, 255, 0.07);
    border-radius: 999px;
    padding: 4px 10px;
    color: #d4d4d8;
    font-size: 12px;
}

.crumb-btn:hover {
    background-color: rgba(255, 255, 255, 0.14);
    color: #ffffff;
}

.crumb-btn-last {
    background-color: rgba(255, 255, 255, 0.12);
    border-radius: 999px;
    padding: 4px 10px;
    color: #f4f4f5;
    font-size: 12px;
    font-weight: 500;
}

.pill-btn {
    background-color: rgba(255, 255, 255, 0.06);
    border-radius: 999px;
    padding: 4px 12px;
    color: #d4d4d8;
    font-size: 12px;
}

.pill-btn:hover {
    background-color: rgba(255, 255, 255, 0.12);
    color: #ffffff;
}

.primary-btn {
    background-color: rgba(255, 255, 255, 0.16);
    border-radius: 999px;
    padding: 5px 14px;
    color: #ffffff;
    font-size: 12px;
    font-weight: 500;
}

.primary-btn:hover {
    background-color: rgba(255, 255, 255, 0.24);
}

entry {
    background-color: rgba(255, 255, 255, 0.06);
    border: none;
    border-radius: 8px;
    color: #f4f4f5;
    padding: 5px 10px;
    caret-color: #f4f4f5;
}

entry:focus {
    background-color: rgba(255, 255, 255, 0.10);
}

flowbox {
    background-color: transparent;
}

flowboxchild {
    background-color: transparent;
    border-radius: 12px;
    border: 1px solid transparent;
    padding: 6px;
}

flowboxchild:hover {
    background-color: rgba(255, 255, 255, 0.05);
}

flowboxchild:selected {
    background-color: rgba(255, 255, 255, 0.14);
    border: 1px solid rgba(255, 255, 255, 0.10);
    color: #ffffff;
}

.thumb-well {
    background-color: rgba(255, 255, 255, 0.05);
    border-radius: 10px;
}

.hidden-badge {
    background-color: rgba(9, 9, 11, 0.85);
    color: #a1a1aa;
    border-radius: 5px;
    padding: 1px 6px;
    font-size: 10px;
    font-weight: 500;
}

.item-name {
    color: #d4d4d8;
    font-size: 12px;
    font-weight: 500;
}

treeview.view {
    background-color: transparent;
    color: #d4d4d8;
}

treeview.view:selected {
    background-color: rgba(255, 255, 255, 0.14);
    color: #ffffff;
}

treeview header button {
    background-color: rgba(9, 9, 11, 0.9);
    color: #a1a1aa;
    border: none;
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
    padding: 7px 10px;
    font-size: 12px;
    font-weight: 500;
}

.card-row {
    background-color: rgba(255, 255, 255, 0.04);
    border-radius: 10px;
    padding: 10px 14px;
}

.footer-bar {
    background-color: rgba(9, 9, 11, 0.52);
    border-radius: 4px 4px 16px 4px;
    padding: 6px 14px;
    color: #a1a1aa;
    font-size: 12px;
}

.dim-label {
    color: #71717a;
    font-size: 12px;
}

.title-label {
    color: #f4f4f5;
    font-size: 18px;
    font-weight: 600;
}

.section-heading {
    color: #e4e4e7;
    font-size: 13px;
    font-weight: 600;
}

.badge-sky {
    background-color: rgba(56, 189, 248, 0.15);
    color: #7dd3fc;
    border-radius: 999px;
    padding: 2px 8px;
    font-size: 11px;
}

.badge-amber {
    background-color: rgba(251, 191, 36, 0.15);
    color: #fcd34d;
    border-radius: 999px;
    padding: 2px 8px;
    font-size: 11px;
}

.badge-green {
    background-color: rgba(52, 211, 153, 0.15);
    color: #6ee7b7;
    border-radius: 999px;
    padding: 2px 8px;
    font-size: 11px;
}

menu {
    background-color: rgba(15, 15, 18, 0.96);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 12px;
    padding: 5px;
}

menuitem {
    color: #d4d4d8;
    border-radius: 7px;
    padding: 5px 12px;
}

menuitem:hover {
    background-color: rgba(255, 255, 255, 0.10);
    color: #ffffff;
}

scrollbar, scrollbar trough {
    background-color: transparent;
    border: none;
}

scrollbar slider {
    background-color: rgba(255, 255, 255, 0.14);
    border-radius: 999px;
    min-width: 5px;
    min-height: 5px;
}

scrollbar slider:hover {
    background-color: rgba(255, 255, 255, 0.26);
}

.error-banner {
    background-color: rgba(248, 113, 113, 0.12);
    border-radius: 10px;
    padding: 6px 12px;
    color: #fecaca;
}
"#;
