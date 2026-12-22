// LocalLM's own small parts under the names of shadcn/ui (`@/components/ui/…`), whose files a page never has: the same
// props and Tailwind classes, without Radix. The colours are the tokens `pages.rs` gives Tailwind.
import * as React from "react";
import { createPortal } from "react-dom";
import { clsx } from "clsx";
import { twMerge } from "tailwind-merge";
import { cva } from "class-variance-authority";
const { useState, useRef, useEffect, useContext, createContext, forwardRef, useId } = React;
export const cn = (...a) => twMerge(clsx(a));
const part = (tag, base, name) => { const C = forwardRef(({ className, ...p }, ref) => React.createElement(tag, { ref, className: cn(base, className), ...p })); C.displayName = name; return C; };
// a value the page keeps, or one kept here
const useValue = (value, first, on) => { const [own, set] = useState(first); return [value === undefined ? own : value, v => { if (value === undefined) set(v); on && on(v); }]; };
// `asChild`: the child gets the props instead of a button around it
const Slot = forwardRef(({ children, className, onClick, ...p }, ref) => {
  const c = React.Children.only(children);
  return React.cloneElement(c, { ...p, ref, className: cn(className, c.props.className), onClick: e => { c.props.onClick && c.props.onClick(e); onClick && onClick(e); } });
});

export const buttonVariants = cva("inline-flex items-center justify-center gap-2 whitespace-nowrap rounded-md text-sm font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:pointer-events-none disabled:opacity-50 [&_svg]:size-4 [&_svg]:shrink-0", {
  variants: {
    variant: {
      default: "bg-primary text-primary-foreground hover:bg-primary/90", destructive: "bg-destructive text-destructive-foreground hover:bg-destructive/90",
      outline: "border border-input bg-background hover:bg-accent hover:text-accent-foreground", secondary: "bg-secondary text-secondary-foreground hover:bg-secondary/80",
      ghost: "hover:bg-accent hover:text-accent-foreground", link: "text-primary underline-offset-4 hover:underline",
    },
    size: { default: "h-10 px-4 py-2", sm: "h-9 rounded-md px-3", lg: "h-11 rounded-md px-8", icon: "h-10 w-10" },
  },
  defaultVariants: { variant: "default", size: "default" },
});
export const Button = forwardRef(({ className, variant, size, asChild, ...p }, ref) => {
  const C = asChild ? Slot : "button";
  return <C ref={ref} className={cn(buttonVariants({ variant, size }), className)} {...p} />;
});

export const Card = part("div", "rounded-lg border bg-card text-card-foreground shadow-sm", "Card");
export const CardHeader = part("div", "flex flex-col space-y-1.5 p-6", "CardHeader");
export const CardTitle = part("h3", "text-2xl font-semibold leading-none tracking-tight", "CardTitle");
export const CardDescription = part("p", "text-sm text-muted-foreground", "CardDescription");
export const CardContent = part("div", "p-6 pt-0", "CardContent");
export const CardFooter = part("div", "flex items-center p-6 pt-0", "CardFooter");

const field = "w-full rounded-md border border-input bg-background px-3 py-2 text-sm placeholder:text-muted-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-50";
export const Input = part("input", "flex h-10 " + field, "Input");
export const Textarea = part("textarea", "flex min-h-[80px] " + field, "Textarea");
export const Label = part("label", "text-sm font-medium leading-none", "Label");
export const Separator = forwardRef(({ className, orientation = "horizontal", decorative, ...p }, ref) => <div ref={ref} role="separator" className={cn("shrink-0 bg-border", orientation === "vertical" ? "h-full w-px" : "h-px w-full", className)} {...p} />);
export const Skeleton = part("div", "animate-pulse rounded-md bg-muted", "Skeleton");
export const ScrollArea = part("div", "relative overflow-auto", "ScrollArea");
export const ScrollBar = () => null;

export const badgeVariants = cva("inline-flex items-center rounded-full border px-2.5 py-0.5 text-xs font-semibold transition-colors", {
  variants: { variant: { default: "border-transparent bg-primary text-primary-foreground", secondary: "border-transparent bg-secondary text-secondary-foreground", destructive: "border-transparent bg-destructive text-destructive-foreground", outline: "text-foreground" } },
  defaultVariants: { variant: "default" },
});
export const Badge = ({ className, variant, ...p }) => <div className={cn(badgeVariants({ variant }), className)} {...p} />;

const alert = cva("relative w-full rounded-lg border p-4 [&>svg~*]:pl-7 [&>svg]:absolute [&>svg]:left-4 [&>svg]:top-4 [&>svg]:size-4", { variants: { variant: { default: "bg-background text-foreground", destructive: "border-destructive/50 text-destructive" } }, defaultVariants: { variant: "default" } });
export const Alert = forwardRef(({ className, variant, ...p }, ref) => <div ref={ref} role="alert" className={cn(alert({ variant }), className)} {...p} />);
export const AlertTitle = part("h5", "mb-1 font-medium leading-none tracking-tight", "AlertTitle");
export const AlertDescription = part("div", "text-sm", "AlertDescription");

export const Table = forwardRef(({ className, ...p }, ref) => <div className="relative w-full overflow-auto"><table ref={ref} className={cn("w-full caption-bottom text-sm", className)} {...p} /></div>);
export const TableHeader = part("thead", "[&_tr]:border-b", "TableHeader");
export const TableBody = part("tbody", "[&_tr:last-child]:border-0", "TableBody");
export const TableFooter = part("tfoot", "border-t bg-muted/50 font-medium", "TableFooter");
export const TableRow = part("tr", "border-b transition-colors hover:bg-muted/50", "TableRow");
export const TableHead = part("th", "h-12 px-4 text-left align-middle font-medium text-muted-foreground", "TableHead");
export const TableCell = part("td", "p-4 align-middle", "TableCell");
export const TableCaption = part("caption", "mt-4 text-sm text-muted-foreground", "TableCaption");

export const Switch = forwardRef(({ className, checked, defaultChecked = false, onCheckedChange, ...p }, ref) => {
  const [on, set] = useValue(checked, defaultChecked, onCheckedChange);
  return <button ref={ref} type="button" role="switch" aria-checked={on} onClick={() => set(!on)} className={cn("inline-flex h-6 w-11 shrink-0 items-center rounded-full border-2 border-transparent transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50", on ? "bg-primary" : "bg-input", className)} {...p}>
    <span className={cn("block h-5 w-5 rounded-full bg-background shadow-lg transition-transform", on ? "translate-x-5" : "translate-x-0")} /></button>;
});
export const Checkbox = forwardRef(({ className, checked, defaultChecked = false, onCheckedChange, ...p }, ref) => {
  const [on, set] = useValue(checked, defaultChecked, onCheckedChange);
  return <button ref={ref} type="button" role="checkbox" aria-checked={on === "indeterminate" ? "mixed" : on} onClick={() => set(on !== true)} className={cn("flex h-4 w-4 shrink-0 items-center justify-center rounded-sm border border-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50", on && "bg-primary text-primary-foreground", className)} {...p}>
    {on && <svg viewBox="0 0 24 24" width="12" height="12" fill="none" stroke="currentColor" strokeWidth="3.5" strokeLinecap="round" strokeLinejoin="round"><path d={on === "indeterminate" ? "M5 12h14" : "M5 12l5 5L20 7"} /></svg>}</button>;
});
export const Progress = forwardRef(({ className, value = 0, max = 100, ...p }, ref) => <div ref={ref} role="progressbar" aria-valuenow={value} aria-valuemax={max} className={cn("relative h-4 w-full overflow-hidden rounded-full bg-secondary", className)} {...p}><div className="h-full bg-primary transition-all" style={{ width: `${Math.max(0, Math.min(100, 100 * (value || 0) / max))}%` }} /></div>);
export const Slider = forwardRef(({ className, value, defaultValue, onValueChange, onValueCommit, min = 0, max = 100, step = 1, ...p }, ref) => {
  const [v, set] = useValue(value, defaultValue || [min], onValueChange);
  const one = i => e => { const n = v.slice(); n[i] = Number(e.target.value); set(n); };
  return <div ref={ref} className={cn("relative flex h-5 w-full items-center", className)}>{v.map((x, i) => <input key={i} type="range" min={min} max={max} step={step} value={x} onChange={one(i)} onPointerUp={() => onValueCommit && onValueCommit(v)} className={cn("w-full accent-primary", v.length > 1 && "absolute")} {...p} />)}</div>;
});

const TabsAt = createContext(null);
export function Tabs({ value, defaultValue, onValueChange, className, children, ...p }) {
  const [v, set] = useValue(value, defaultValue, onValueChange);
  return <TabsAt.Provider value={[v, set]}><div className={className} {...p}>{children}</div></TabsAt.Provider>;
}
export const TabsList = part("div", "inline-flex h-10 items-center justify-center rounded-md bg-muted p-1 text-muted-foreground", "TabsList");
export const TabsTrigger = ({ value, className, ...p }) => {
  const [v, set] = useContext(TabsAt), on = v === value;
  return <button type="button" role="tab" aria-selected={on} data-state={on ? "active" : "inactive"} onClick={() => set(value)} className={cn("inline-flex items-center justify-center gap-2 whitespace-nowrap rounded-sm px-3 py-1.5 text-sm font-medium transition-all disabled:opacity-50", on && "bg-background text-foreground shadow-sm", className)} {...p} />;
};
export const TabsContent = ({ value, className, forceMount, ...p }) => useContext(TabsAt)[0] === value ? <div role="tabpanel" className={cn("mt-2", className)} {...p} /> : null;

// what opens over the page: a dialog, a sheet, a confirmation
const DialogAt = createContext(null);
export function Dialog({ open, defaultOpen = false, onOpenChange, children }) {
  const [on, set] = useValue(open, defaultOpen, onOpenChange);
  return <DialogAt.Provider value={[on, set, useId()]}>{children}</DialogAt.Provider>;
}
export const DialogTrigger = ({ asChild, ...p }) => { const [, set] = useContext(DialogAt), C = asChild ? Slot : "button"; return <C {...p} onClick={e => { p.onClick && p.onClick(e); set(true); }} />; };
export const DialogClose = ({ asChild, ...p }) => { const [, set] = useContext(DialogAt), C = asChild ? Slot : "button"; return <C {...p} onClick={e => { p.onClick && p.onClick(e); set(false); }} />; };
export const DialogPortal = ({ children }) => children;
export const DialogOverlay = () => null;
const over = (place, cross) => forwardRef(({ className, children, side = "right", ...p }, ref) => {
  const [on, set, id] = useContext(DialogAt), box = useRef();
  useEffect(() => {
    if (!on) return;
    const was = document.activeElement, key = e => { if (e.key === "Escape") set(false); };
    addEventListener("keydown", key);
    const first = box.current && box.current.querySelector("input,textarea,select,button,[tabindex]");
    if (first) first.focus();
    return () => { removeEventListener("keydown", key); was && was.focus && was.focus(); };
  }, [on]);
  if (!on) return null;
  return createPortal(<div className="fixed inset-0 z-50"><div className="absolute inset-0 bg-black/60" onClick={() => cross && set(false)} />
    <div ref={n => { box.current = n; if (typeof ref === "function") ref(n); else if (ref) ref.current = n; }} role="dialog" aria-modal="true" aria-labelledby={id} className={cn("absolute grid gap-4 border bg-background p-6 text-foreground shadow-lg", typeof place === "function" ? place(side) : place, className)} {...p}>{children}
      {cross && <button type="button" aria-label="Close" onClick={() => set(false)} className="absolute right-4 top-4 opacity-70 hover:opacity-100"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="2"><path d="M18 6 6 18M6 6l12 12" /></svg></button>}</div></div>, document.body);
});
const middle = "left-1/2 top-1/2 max-h-[90vh] w-[calc(100%-2rem)] max-w-lg -translate-x-1/2 -translate-y-1/2 overflow-auto rounded-lg";
export const DialogContent = over(middle, true);
export const DialogHeader = part("div", "flex flex-col space-y-1.5 text-left", "DialogHeader");
export const DialogFooter = part("div", "flex flex-col-reverse gap-2 sm:flex-row sm:justify-end", "DialogFooter");
export const DialogTitle = forwardRef(({ className, ...p }, ref) => <h2 ref={ref} id={useContext(DialogAt)[2]} className={cn("text-lg font-semibold leading-none tracking-tight", className)} {...p} />);
export const DialogDescription = part("p", "text-sm text-muted-foreground", "DialogDescription");
export { Dialog as AlertDialog, DialogTrigger as AlertDialogTrigger, DialogHeader as AlertDialogHeader, DialogFooter as AlertDialogFooter, DialogTitle as AlertDialogTitle, DialogDescription as AlertDialogDescription,
  Dialog as Sheet, DialogTrigger as SheetTrigger, DialogClose as SheetClose, DialogHeader as SheetHeader, DialogFooter as SheetFooter, DialogTitle as SheetTitle, DialogDescription as SheetDescription };
export const AlertDialogContent = over(middle, false);
export const SheetContent = over(side => ({ right: "inset-y-0 right-0 w-3/4 max-w-sm content-start", left: "inset-y-0 left-0 w-3/4 max-w-sm content-start", top: "inset-x-0 top-0", bottom: "inset-x-0 bottom-0" })[side], true);
export const AlertDialogAction = ({ className, ...p }) => <DialogClose className={cn(buttonVariants(), className)} {...p} />;
export const AlertDialogCancel = ({ className, ...p }) => <DialogClose className={cn(buttonVariants({ variant: "outline" }), className)} {...p} />;

// what opens beside its button: a menu, a popover, a select's list
const PopAt = createContext(null);
function Pop({ open, defaultOpen = false, onOpenChange, children }) {
  const [on, set] = useValue(open, defaultOpen, onOpenChange), box = useRef();
  useEffect(() => {
    if (!on) return;
    const out = e => { if (e.type === "keydown" ? e.key === "Escape" : !box.current.contains(e.target)) set(false); };
    addEventListener("pointerdown", out); addEventListener("keydown", out);
    return () => { removeEventListener("pointerdown", out); removeEventListener("keydown", out); };
  }, [on]);
  return <PopAt.Provider value={[on, set]}><div ref={box} className="relative inline-block text-left">{children}</div></PopAt.Provider>;
}
const PopTrigger = ({ asChild, ...p }) => { const [on, set] = useContext(PopAt), C = asChild ? Slot : "button"; return <C aria-expanded={on} {...p} onClick={e => { p.onClick && p.onClick(e); set(!on); }} />; };
const popBox = "absolute z-50 mt-1 rounded-md border bg-popover text-popover-foreground shadow-md";
const PopContent = base => ({ className, align = "center", side, sideOffset, ...p }) => useContext(PopAt)[0] ? <div className={cn(popBox, base, align === "end" ? "right-0" : align === "start" ? "left-0" : "left-1/2 -translate-x-1/2", side === "top" && "bottom-full mb-1", className)} {...p} /> : null;
export { Pop as Popover, PopTrigger as PopoverTrigger, Pop as DropdownMenu, PopTrigger as DropdownMenuTrigger };
export const PopoverContent = PopContent("w-72 p-4"), DropdownMenuContent = PopContent("min-w-[8rem] p-1");
export const DropdownMenuItem = ({ className, onSelect, inset, ...p }) => { const [, set] = useContext(PopAt); return <button type="button" role="menuitem" {...p} onClick={e => { p.onClick && p.onClick(e); onSelect && onSelect(e); set(false); }} className={cn("flex w-full items-center gap-2 rounded-sm px-2 py-1.5 text-left text-sm hover:bg-accent [&_svg]:size-4", className)} />; };
export const DropdownMenuLabel = part("div", "px-2 py-1.5 text-sm font-semibold", "DropdownMenuLabel");
export const DropdownMenuSeparator = part("div", "-mx-1 my-1 h-px bg-muted", "DropdownMenuSeparator");
export const DropdownMenuGroup = part("div", "", "DropdownMenuGroup");

// a select: its items' words are read from what the page put inside
const SelectAt = createContext(null);
const labels = (kids, to = {}) => { React.Children.forEach(kids, c => { if (!React.isValidElement(c)) return; if (c.type === SelectItem) to[c.props.value] = c.props.children; else labels(c.props.children, to); }); return to; };
export function Select({ value, defaultValue, onValueChange, disabled, name, children }) {
  const [v, set] = useValue(value, defaultValue, onValueChange), [open, setOpen] = useState(false);
  return <SelectAt.Provider value={{ v, set: x => { set(x); setOpen(false); }, words: labels(children), disabled }}>{name && <input type="hidden" name={name} value={v || ""} />}<Wide open={open} set={setOpen}>{children}</Wide></SelectAt.Provider>;
}
function Wide({ open, set, children }) {
  const box = useRef();
  useEffect(() => {
    if (!open) return;
    const out = e => { if (e.type === "keydown" ? e.key === "Escape" : !box.current.contains(e.target)) set(false); };
    addEventListener("pointerdown", out); addEventListener("keydown", out);
    return () => { removeEventListener("pointerdown", out); removeEventListener("keydown", out); };
  }, [open]);
  return <PopAt.Provider value={[open, set]}><div ref={box} className="relative w-full">{children}</div></PopAt.Provider>;
}
export const SelectTrigger = forwardRef(({ className, children, ...p }, ref) => {
  const [on, set] = useContext(PopAt), s = useContext(SelectAt);
  return <button ref={ref} type="button" role="combobox" aria-expanded={on} disabled={s.disabled} onClick={() => set(!on)} className={cn("flex h-10 items-center justify-between gap-2 " + field, className)} {...p}>{children}<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="2" className="opacity-50"><path d="m6 9 6 6 6-6" /></svg></button>;
});
export const SelectValue = ({ placeholder, children }) => { const s = useContext(SelectAt); return <span className={s.v ? "" : "text-muted-foreground"}>{children || (s.v ? s.words[s.v] ?? s.v : placeholder)}</span>; };
export const SelectContent = ({ className, position, ...p }) => useContext(PopAt)[0] ? <div role="listbox" className={cn(popBox, "max-h-72 w-full min-w-[8rem] overflow-auto p-1", className)} {...p} /> : null;
export const SelectItem = ({ value, className, children, disabled, ...p }) => { const s = useContext(SelectAt), on = s.v === value; return <button type="button" role="option" aria-selected={on} disabled={disabled} onClick={() => s.set(value)} className={cn("flex w-full items-center rounded-sm py-1.5 pl-2 pr-8 text-left text-sm hover:bg-accent disabled:opacity-50", on && "bg-accent font-medium", className)} {...p}>{children}</button>; };
export const SelectGroup = part("div", "", "SelectGroup"), SelectLabel = part("div", "px-2 py-1.5 text-sm font-semibold", "SelectLabel"), SelectSeparator = DropdownMenuSeparator;

const TipAt = createContext(null);
export const TooltipProvider = ({ children }) => children;
export const Tooltip = ({ children }) => { const [on, set] = useState(false); return <TipAt.Provider value={on}><span className="relative inline-flex" onMouseEnter={() => set(true)} onMouseLeave={() => set(false)} onFocus={() => set(true)} onBlur={() => set(false)}>{children}</span></TipAt.Provider>; };
export const TooltipTrigger = ({ asChild, ...p }) => { const C = asChild ? Slot : "button"; return <C {...p} />; };
export const TooltipContent = ({ className, side = "top", sideOffset, align, ...p }) => useContext(TipAt) ? <span role="tooltip" className={cn("absolute z-50 whitespace-nowrap rounded-md border bg-popover px-3 py-1.5 text-sm text-popover-foreground shadow-md", { top: "bottom-full left-1/2 mb-1 -translate-x-1/2", bottom: "top-full left-1/2 mt-1 -translate-x-1/2", left: "right-full top-1/2 mr-1 -translate-y-1/2", right: "left-full top-1/2 ml-1 -translate-y-1/2" }[side], className)} {...p} /> : null;

const RadioAt = createContext(null);
export const RadioGroup = ({ value, defaultValue, onValueChange, className, ...p }) => { const [v, set] = useValue(value, defaultValue, onValueChange); return <RadioAt.Provider value={[v, set]}><div role="radiogroup" className={cn("grid gap-2", className)} {...p} /></RadioAt.Provider>; };
export const RadioGroupItem = ({ value, className, ...p }) => { const [v, set] = useContext(RadioAt), on = v === value; return <button type="button" role="radio" aria-checked={on} onClick={() => set(value)} className={cn("flex h-4 w-4 items-center justify-center rounded-full border border-primary text-primary", className)} {...p}>{on && <span className="h-2 w-2 rounded-full bg-primary" />}</button>; };

const FoldAt = createContext(null), FoldItem = createContext(null);
export const Accordion = ({ type = "single", collapsible, value, defaultValue, onValueChange, className, ...p }) => {
  const [v, set] = useValue(value, defaultValue || (type === "multiple" ? [] : ""), onValueChange);
  const has = x => type === "multiple" ? v.includes(x) : v === x;
  const flip = x => set(type === "multiple" ? (has(x) ? v.filter(y => y !== x) : [...v, x]) : has(x) ? (collapsible ? "" : x) : x);
  return <FoldAt.Provider value={{ has, flip }}><div className={className} {...p} /></FoldAt.Provider>;
};
export const AccordionItem = ({ value, className, ...p }) => <FoldItem.Provider value={value}><div className={cn("border-b", className)} {...p} /></FoldItem.Provider>;
export const AccordionTrigger = ({ className, children, ...p }) => { const f = useContext(FoldAt), v = useContext(FoldItem), on = f.has(v); return <button type="button" aria-expanded={on} onClick={() => f.flip(v)} className={cn("flex w-full items-center justify-between py-4 text-left font-medium hover:underline", className)} {...p}>{children}<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="2" className={cn("transition-transform", on && "rotate-180")}><path d="m6 9 6 6 6-6" /></svg></button>; };
export const AccordionContent = ({ className, ...p }) => { const f = useContext(FoldAt), v = useContext(FoldItem); return f.has(v) ? <div className={cn("pb-4 text-sm", className)} {...p} /> : null; };

export const Avatar = part("span", "relative flex h-10 w-10 shrink-0 items-center justify-center overflow-hidden rounded-full bg-muted", "Avatar");
export const AvatarImage = ({ className, ...p }) => { const [bad, set] = useState(!p.src); return bad ? null : <img className={cn("absolute inset-0 h-full w-full object-cover", className)} onError={() => set(true)} {...p} />; };
export const AvatarFallback = part("span", "text-sm font-medium", "AvatarFallback");
