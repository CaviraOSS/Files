pub const APP_CSS: &str = r#"
window, .app-root {
    background-color: #050507;
    color: #d4d4d8;
    font-family: "Inter", "Cantarell", "Noto Sans", system-ui, sans-serif;
    font-size: 13px;
}

.tab-bar {
    padding: 6px 8px 4px 8px;
    background-color: #000000;
}

.tab-pill {
    background-color: rgba(255, 255, 255, 0.04);
    border: 1px solid transparent;
    border-radius: 10px;
    padding: 4px 10px;
    color: #a1a1aa;
}

.tab-pill:hover {
    background-color: rgba(255, 255, 255, 0.09);
    color: #f4f4f5;
}

.tab-pill-active {
    background-color: rgba(255, 255, 255, 0.12);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 10px;
    padding: 4px 10px;
    color: #f4f4f5;
    font-weight: 500;
}

.panel {
    background-color: rgba(9, 9, 11, 0.85);
    border: 1px solid rgba(255, 255, 255, 0.06);
    border-radius: 14px;
}

.sidebar-section-label {
    color: #71717a;
    font-size: 11px;
    font-weight: 600;
    padding: 6px 8px 2px 8px;
}

.sidebar-item {
    background-color: rgba(255, 255, 255, 0.04);
    border: 1px solid transparent;
    border-radius: 8px;
    padding: 6px 10px;
    color: #d4d4d8;
}

.sidebar-item:hover {
    background-color: rgba(255, 255, 255, 0.10);
    color: #f4f4f5;
}

.sidebar-item-active {
    background-color: rgba(255, 255, 255, 0.12);
    border: 1px solid rgba(255, 255, 255, 0.10);
    border-left: 2px solid #38bdf8;
    border-radius: 8px;
    padding: 6px 10px;
    color: #ffffff;
    font-weight: 500;
}

.tree-item {
    background-color: transparent;
    border: 1px solid transparent;
    border-radius: 7px;
    padding: 4px 8px;
    color: #d4d4d8;
}

.tree-item:hover {
    background-color: rgba(255, 255, 255, 0.06);
    color: #f4f4f5;
}

.tree-item-active {
    background-color: rgba(255, 255, 255, 0.09);
    border: 1px solid rgba(255, 255, 255, 0.10);
    border-left: 2px solid #38bdf8;
    border-radius: 7px;
    padding: 4px 8px;
    color: #ffffff;
    font-weight: 500;
}

.toolbar-box {
    background-color: rgba(9, 9, 11, 0.85);
    border: 1px solid rgba(255, 255, 255, 0.06);
    border-radius: 12px;
    padding: 4px 8px;
}

.ghost-btn {
    background-color: transparent;
    border: 1px solid transparent;
    border-radius: 8px;
    padding: 4px 8px;
    color: #a1a1aa;
}

.ghost-btn:hover {
    background-color: rgba(255, 255, 255, 0.09);
    color: #f4f4f5;
}

.ghost-btn-active {
    background-color: rgba(255, 255, 255, 0.14);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 8px;
    padding: 4px 8px;
    color: #ffffff;
}

.pill-btn {
    background-color: rgba(255, 255, 255, 0.06);
    border: 1px solid rgba(255, 255, 255, 0.06);
    border-radius: 999px;
    padding: 4px 12px;
    color: #d4d4d8;
}

.pill-btn:hover {
    background-color: rgba(255, 255, 255, 0.12);
    color: #ffffff;
}

.primary-btn {
    background-color: rgba(255, 255, 255, 0.16);
    border: 1px solid rgba(255, 255, 255, 0.12);
    border-radius: 999px;
    padding: 5px 14px;
    color: #ffffff;
    font-weight: 500;
}

.primary-btn:hover {
    background-color: rgba(255, 255, 255, 0.24);
}

.danger-btn {
    background-color: rgba(248, 113, 113, 0.14);
    border: 1px solid rgba(248, 113, 113, 0.22);
    border-radius: 999px;
    padding: 5px 12px;
    color: #fca5a5;
}

.danger-btn:hover {
    background-color: rgba(248, 113, 113, 0.24);
    color: #fecaca;
}

.crumb-btn {
    background-color: rgba(255, 255, 255, 0.05);
    border: none;
    border-radius: 7px;
    padding: 3px 8px;
    color: #d4d4d8;
}

.crumb-btn:hover {
    background-color: rgba(255, 255, 255, 0.12);
    color: #ffffff;
}

entry {
    background-color: rgba(255, 255, 255, 0.06);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 8px;
    color: #f4f4f5;
    padding: 4px 10px;
}

entry:focus {
    border-color: rgba(56, 189, 248, 0.6);
    background-color: rgba(255, 255, 255, 0.09);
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
    background-color: #09090b;
    color: #a1a1aa;
    border: none;
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
    padding: 6px 8px;
    font-size: 12px;
    font-weight: 500;
}

flowboxchild {
    border-radius: 12px;
    padding: 2px;
    background-color: transparent;
}

flowboxchild:hover {
    background-color: rgba(255, 255, 255, 0.05);
}

flowboxchild:selected {
    background-color: rgba(255, 255, 255, 0.14);
    color: #ffffff;
}

.card-row {
    background-color: rgba(255, 255, 255, 0.04);
    border: 1px solid rgba(255, 255, 255, 0.05);
    border-radius: 10px;
    padding: 10px 14px;
}

.footer-bar {
    background-color: rgba(9, 9, 11, 0.85);
    border: 1px solid rgba(255, 255, 255, 0.06);
    border-radius: 12px;
    padding: 4px 12px;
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
    font-size: 14px;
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
    background-color: #111114;
    border: 1px solid rgba(255, 255, 255, 0.10);
    border-radius: 10px;
    padding: 4px;
}

menuitem {
    color: #d4d4d8;
    border-radius: 6px;
    padding: 5px 12px;
}

menuitem:hover {
    background-color: rgba(255, 255, 255, 0.10);
    color: #ffffff;
}

scrollbar slider {
    background-color: rgba(255, 255, 255, 0.16);
    border-radius: 999px;
    min-width: 6px;
    min-height: 6px;
}

scrollbar slider:hover {
    background-color: rgba(255, 255, 255, 0.28);
}

.error-banner {
    background-color: rgba(248, 113, 113, 0.12);
    border: 1px solid rgba(248, 113, 113, 0.22);
    border-radius: 10px;
    padding: 6px 12px;
    color: #fecaca;
}
"#;
