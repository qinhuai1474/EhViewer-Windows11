import { useEffect, useState } from "react";
import { settingNumber } from "../lib/settingNumber";

export function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <section className="st-section">
      <h2 className="st-title">{title}</h2>
      {children}
    </section>
  );
}

export function CollapseSection({
  title,
  defaultOpen = false,
  children,
}: {
  title: string;
  defaultOpen?: boolean;
  children: React.ReactNode;
}) {
  const [open, setOpen] = useState(defaultOpen);
  return (
    <section className="st-section">
      <button
        className="st-collapse-head"
        onClick={() => setOpen((o) => !o)}
        aria-expanded={open}
      >
        <span className="st-collapse-title">{title}</span>
        <span className="st-collapse-arrow">{open ? "▾" : "▸"}</span>
      </button>
      {open && children}
    </section>
  );
}

export function SelectSetting(props: {
  label: string;
  value: string | number;
  options: { value: string | number; label: string }[];
  onChange: (v: string) => void;
}) {
  return (
    <label className="st-field">
      <span>{props.label}</span>
      <select value={props.value} onChange={(e) => props.onChange(e.target.value)}>
        {props.options.map((o) => (
          <option key={o.value} value={o.value}>{o.label}</option>
        ))}
      </select>
    </label>
  );
}

export function SwitchSetting(props: { label: string; checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <label className="st-field st-switch">
      <span>{props.label}</span>
      <input type="checkbox" checked={props.checked} onChange={(e) => props.onChange(e.target.checked)} />
    </label>
  );
}

export function CookieInput(props: { label: string; value: string; onChange: (v: string) => void }) {
  return (
    <label className="st-field">
      <span>{props.label}</span>
      <input type="text" value={props.value} onChange={(e) => props.onChange(e.target.value)} />
    </label>
  );
}

export function TextSetting(props: { label: string; value: string; placeholder?: string; onChange: (v: string) => void }) {
  const [draft, setDraft] = useState(props.value);
  useEffect(() => setDraft(props.value), [props.value]);
  const commit = () => { if (draft !== props.value) props.onChange(draft); };
  return (
    <label className="st-field">
      <span>{props.label}</span>
      <input
        type="text"
        value={draft}
        placeholder={props.placeholder}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
      />
    </label>
  );
}

export function NumberSetting(props: { label: string; value: number; min?: number; max?: number; onChange: (v: number) => void }) {
  const [draft, setDraft] = useState(String(props.value));
  useEffect(() => setDraft(String(props.value)), [props.value]);
  const commit = () => {
    const next = settingNumber(draft, props.value, props.min, props.max);
    setDraft(String(next));
    if (next !== props.value) props.onChange(next);
  };
  return (
    <label className="st-field">
      <span>{props.label}</span>
      <input
        type="number" min={props.min ?? 0} max={props.max ?? 4294967295} step={1}
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
      />
    </label>
  );
}

export function TextAreaSetting(props: { label: string; value: string; placeholder?: string; onChange: (v: string) => void }) {
  const [draft, setDraft] = useState(props.value);
  useEffect(() => setDraft(props.value), [props.value]);
  const commit = () => { if (draft !== props.value) props.onChange(draft); };
  return (
    <label className="st-field">
      <span>{props.label}</span>
      <textarea
        value={draft}
        rows={4}
        placeholder={props.placeholder}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commit}
      />
    </label>
  );
}
