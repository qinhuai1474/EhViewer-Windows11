import { useLayoutEffect, useRef, type ReactNode } from "react";

export function Modal({ title, className, onClose, children }: {
  title: string;
  className: string;
  onClose?: () => void;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const dialog = ref.current!;
    dialog.showModal();
    dialog.querySelector<HTMLElement>("[data-initial-focus]")?.focus();
    return () => dialog.close();
  }, []);

  return (
    <dialog ref={ref} className={className} aria-label={title}
      onCancel={e => { e.preventDefault(); onClose?.(); }}
      onMouseDown={e => {
        if (e.target !== e.currentTarget) return;
        const box = e.currentTarget.getBoundingClientRect();
        if (e.clientX < box.left || e.clientX > box.right || e.clientY < box.top || e.clientY > box.bottom) onClose?.();
      }}>
      {children}
    </dialog>
  );
}
