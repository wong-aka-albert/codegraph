/**
 * 业务视图共用的一行过滤控件（失焦/回车提交）。
 *
 * 本文件包含:
 * - [`TextFilter`] —文本过滤，可选内联 `×` 一键清空（焦点表这类"有值就收窄"的参数）;
 * - [`NumberFilter`] —整数预算输入，提交时夹到 `min..=max`，非法输入回滚到上一次的有效值。
 *
 * 为什么集中在这里:契约与数据模型以前各自复制了一份同样的控件，筛选又分散在左栏与画布
 * 工具栏两处；统一成一份后，左栏是唯一的筛选入口，工具栏只保留摘要与上下文动作。
 */

import { useEffect, useState } from "react";

interface TextFilterProps {
  label: string;
  value: string | null;
  placeholder: string;
  /** 有值时在输入框内显示 `×`（焦点表等单值参数的清除入口）。 */
  clearable?: boolean;
  onCommit(value: string | null): void;
}

export function TextFilter({ label, value, placeholder, clearable, onCommit }: TextFilterProps) {
  const [draft, setDraft] = useState(value ?? "");
  useEffect(() => setDraft(value ?? ""), [value]);
  const commit = () => {
    const next = draft.trim();
    if (next === (value ?? "").trim()) return;
    onCommit(next === "" ? null : next);
  };
  return (
    <label className="contract-field">
      {label}
      <span className="field-input">
        <input
          value={draft}
          placeholder={placeholder}
          onChange={(event) => setDraft(event.target.value)}
          onBlur={commit}
          onKeyDown={(event) => {
            if (event.key !== "Enter") return;
            event.preventDefault();
            commit();
          }}
        />
        {clearable && draft !== "" && (
          <button
            type="button"
            className="field-clear"
            title={`清除${label}`}
            aria-label={`清除${label}`}
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => {
              setDraft("");
              onCommit(null);
            }}
          >×</button>
        )}
      </span>
    </label>
  );
}

interface NumberFilterProps {
  label: string;
  value: number;
  min: number;
  max: number;
  onCommit(value: number): void;
}

export function NumberFilter({ label, value, min, max, onCommit }: NumberFilterProps) {
  const [draft, setDraft] = useState(String(value));
  useEffect(() => setDraft(String(value)), [value]);
  const commit = () => {
    const parsed = Number(draft);
    if (!Number.isFinite(parsed)) {
      setDraft(String(value));
      return;
    }
    const clamped = Math.max(min, Math.min(max, Math.round(parsed)));
    setDraft(String(clamped));
    if (clamped !== value) onCommit(clamped);
  };
  return (
    <label className="contract-field">{label}
      <input
        type="number"
        min={min}
        max={max}
        value={draft}
        onChange={(event) => setDraft(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key !== "Enter") return;
          event.preventDefault();
          commit();
        }}
      />
    </label>
  );
}