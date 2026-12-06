import type { ViewKind } from "../api/types";
import type { ViewRecipe } from "../state/recipe";
import { shortPath } from "./ui";

const viewLabels: Record<ViewKind, string> = {
  architecture: "分层架构",
  flow: "执行流",
  domain: "领域模型",
  butterfly: "蝴蝶流",
  path: "路径",
  dsm: "DSM",
  treemap: "Treemap",
};

interface Props {
  recipe: ViewRecipe;
  theme: "dark" | "light";
  leftOpen: boolean;
  rightOpen: boolean;
  canBack: boolean;
  canForward: boolean;
  onToggleLeft(): void;
  onToggleRight(): void;
  onToggleTheme(): void;
  onBack(): void;
  onForward(): void;
  onView(view: ViewKind): void;
  onSearch(): void;
  onAudit(): void;
  onImpact(): void;
  onCopyRecipe(): void;
  onImportRecipe(): void;
  stale: { changed: number; removed: number; sample: string[] } | null;
  onDismissStale(): void;
}

function breadcrumbDetail(recipe: ViewRecipe): { raw: string; display: string } | null {
  switch (recipe.view) {
    case "domain": {
      const text = recipe.domainScope ?? "全仓核心";
      return { raw: text, display: text };
    }
    case "flow":
    case "butterfly":
      return recipe.focus ? { raw: recipe.focus, display: shortPath(recipe.focus) } : null;
    case "path": {
      if (recipe.from && recipe.to) {
        return {
          raw: `${recipe.from} → ${recipe.to}`,
          display: `${shortPath(recipe.from, 24)} → ${shortPath(recipe.to, 24)}`,
        };
      }
      const single = recipe.from ?? recipe.to;
      return single ? { raw: single, display: shortPath(single) } : null;
    }
    default:
      return null;
  }
}

export function TopBar(props: Props) {
  const { recipe } = props;
  const detail = breadcrumbDetail(recipe);
  return (
    <header className="topbar">
      <div className="brand">
        <span className="brand-mark" aria-hidden="true">
          <svg width="24" height="24" viewBox="0 0 24 24" fill="none">
            <defs>
              <linearGradient id="cg-brand-grad" x1="0" y1="0" x2="24" y2="24" gradientUnits="userSpaceOnUse">
                <stop offset="0%" stopColor="#2563EB" />
                <stop offset="100%" stopColor="#1D4ED8" />
              </linearGradient>
            </defs>
            <rect width="24" height="24" rx="6" fill="url(#cg-brand-grad)" />
            <line x1="16.5" y1="7" x2="16.5" y2="17" stroke="#93C5FD" strokeOpacity="0.55" strokeWidth="1.35" strokeLinecap="round" />
            <path d="M16.5 7 L7 12 L16.5 17" stroke="#FFFFFF" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" />
            <circle cx="7" cy="12" r="2.3" fill="#FFFFFF" />
            <circle cx="16.5" cy="7" r="2.15" fill="#93C5FD" />
            <circle cx="16.5" cy="17" r="2.15" fill="#FFFFFF" />
          </svg>
        </span>
        <strong>CodeGraph</strong>
      </div>
      <div className="history-buttons">
        <button title="后退 (Alt+←)" disabled={!props.canBack} onClick={props.onBack}>←</button>
        <button title="前进 (Alt+→)" disabled={!props.canForward} onClick={props.onForward}>→</button>
      </div>
      <nav className="view-tabs" aria-label="视图切换">
        <button
          className={recipe.view === "architecture" ? "active" : ""}
          onClick={() => props.onView("architecture")}
        >分层架构</button>
        <button
          className={recipe.view === "flow" ? "active" : ""}
          onClick={() => props.onView("flow")}
        >执行流</button>
        <button
          className={recipe.view === "domain" ? "active" : ""}
          onClick={() => props.onView("domain")}
        >领域模型</button>
        <button
          className={recipe.view === "butterfly" ? "active" : ""}
          onClick={() => props.onView("butterfly")}
        >蝴蝶流</button>
        <button
          className={recipe.view === "path" ? "active" : ""}
          onClick={() => props.onView("path")}
        >路径追踪</button>
        <button
          className={recipe.view === "dsm" ? "active" : ""}
          onClick={() => props.onView("dsm")}
        >DSM</button>
        <button
          className={recipe.view === "treemap" ? "active" : ""}
          onClick={() => props.onView("treemap")}
        >Treemap</button>
      </nav>
      <div className="breadcrumbs" title={detail?.raw ?? "当前仓库"}>
        <span>工作区</span><span>›</span>
        <span>{viewLabels[recipe.view]}</span>
        {detail && <><span>›</span><strong>{detail.display}</strong></>}
      </div>
      {props.stale && (
        <div
          className="stale-status"
          role="status"
          title={`索引已过期：${props.stale.changed} 个变更，${props.stale.removed} 个删除。请运行 codegraph index 重建索引。`}
        >
          <span>索引过期 · {props.stale.changed + props.stale.removed}</span>
          <button aria-label="关闭索引过期提示" title="关闭提示" onClick={props.onDismissStale}>×</button>
        </div>
      )}
      <div className="overlay-toggles">
        <button className={recipe.audit ? "active audit" : ""} onClick={props.onAudit}>Audit</button>
        <button
          className={recipe.impact ? "active impact" : ""}
          title="影响面分析 (Blast Radius)"
          onClick={props.onImpact}
        >Blast</button>
      </div>
      <button
        className="command-button"
        title="搜索符号 (Ctrl+K / ⌘K)"
        aria-label="搜索符号"
        onClick={props.onSearch}
      ><kbd>Ctrl K</kbd></button>
      <div className="recipe-actions">
        <button title="复制含 ViewRecipe 的 URL" onClick={props.onCopyRecipe}>复制</button>
        <button title="导入 URL 或 hash 配方" onClick={props.onImportRecipe}>导入</button>
      </div>
      <button
        className="theme-toggle"
        title={props.theme === "dark" ? "当前暗色主题，点击切换为亮色" : "当前亮色主题，点击切换为暗色"}
        aria-label="切换主题"
        onClick={props.onToggleTheme}
      >{props.theme === "dark" ? "☀ 亮色" : "☾ 暗色"}</button>
      <div className="panel-toggles">
        <button
          className={`chrome-toggle ${props.leftOpen ? "active" : ""}`}
          title="折叠/展开左侧导览栏 (快捷键 [)"
          aria-label="切换左侧导览栏"
          onClick={props.onToggleLeft}
        >
          <svg width="15" height="15" viewBox="0 0 15 15" fill="none" aria-hidden="true">
            <rect x="1.5" y="2.5" width="12" height="10" rx="1.8" stroke="currentColor" strokeWidth="1.3" />
            {props.leftOpen && <rect x="2.2" y="3.2" width="3.2" height="8.6" rx="0.8" fill="currentColor" fillOpacity="0.24" />}
            <line x1="5.7" y1="2.5" x2="5.7" y2="12.5" stroke="currentColor" strokeWidth="1.3" />
          </svg>
        </button>
        <button
          className={`chrome-toggle ${props.rightOpen ? "active" : ""}`}
          title="展开/收起右侧源码检视器 (快捷键 ])"
          aria-label="切换右侧检视器"
          onClick={props.onToggleRight}
        >
          <svg width="15" height="15" viewBox="0 0 15 15" fill="none" aria-hidden="true">
            <rect x="1.5" y="2.5" width="12" height="10" rx="1.8" stroke="currentColor" strokeWidth="1.3" />
            {props.rightOpen && <rect x="9.6" y="3.2" width="3.2" height="8.6" rx="0.8" fill="currentColor" fillOpacity="0.24" />}
            <line x1="9.3" y1="2.5" x2="9.3" y2="12.5" stroke="currentColor" strokeWidth="1.3" />
          </svg>
        </button>
      </div>
    </header>
  );
}