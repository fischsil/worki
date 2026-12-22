import clsx from "clsx";
import { FolderGit2, FolderPlus, ListFilter, Plus, Server } from "lucide-react";
import { useEffect, useRef, useState } from "react";

import { type AccountAgent, accountsOf, agentTitle, builtInAgents, type Project, projectAccounts } from "../lib/api";
import { type useAddProject, useAgentSettings, useIsolationSettings, useReorderProjects } from "../lib/queries";
import { useUi } from "../lib/store";
import { accountName } from "./Accounts";
import { AgentIcon } from "./AgentIcon";
import { below, FloatingPanel } from "./Floating";
import { Menu } from "./Menu";
import { IconButton } from "./ui";

/** An account and the project's agents that sign in with it. */
type AccountUse = { name: string; agents: AccountAgent[] };

/** The accounts the project's agents sign in with, agents on the same account together. */
export function useProjectAccounts(project: Project): AccountUse[] {
  const { data: agents } = useAgentSettings();
  const { data: isolation } = useIsolationSettings();
  if (!agents || !isolation) return [];
  const groups = new Map<string, AccountUse>();
  for (const { agent, account } of projectAccounts(project, agents, isolation)) {
    const key = account.email ?? account.id;
    if (!groups.has(key)) groups.set(key, { name: accountName(agents.accounts, account), agents: [] });
    groups.get(key)!.agents.push(agent);
  }
  return [...groups.values()];
}

/** The project's path and accounts, under its row while the row is hovered and no menu of it is open. */
export function ProjectCard({ path, accounts }: { path: string; accounts: AccountUse[] }) {
  const probe = useRef<HTMLSpanElement>(null);
  const [row, setRow] = useState<DOMRect | null>(null);

  useEffect(() => {
    const el = probe.current?.parentElement;
    if (!el) return;
    const enter = () => !el.querySelector("[data-open]") && setRow(el.getBoundingClientRect());
    const leave = () => setRow(null);
    el.addEventListener("mouseenter", enter);
    el.addEventListener("mouseleave", leave);
    return () => {
      el.removeEventListener("mouseenter", enter);
      el.removeEventListener("mouseleave", leave);
    };
  }, []);

  return (
    <>
      <span ref={probe} hidden />
      {row && (
        <FloatingPanel
          place={(r) => ({ x: row.left + 24, y: below(row, "start")(r).y })}
          onClose={() => setRow(null)}
          className="pointer-events-none flex flex-col gap-0.5 rounded-md border border-line bg-elevated px-2 py-1 fs-sidebar-xs text-muted shadow-lg"
          style={{ width: row.width - 28 }}
        >
          <ProjectCardBody path={path} accounts={accounts} />
        </FloatingPanel>
      )}
    </>
  );
}

function ProjectCardBody({ path, accounts }: { path: string; accounts: AccountUse[] }) {
  return (
    <>
      <span className="break-all">{path}</span>
      {accounts.length > 0 && (
        <span className="flex flex-wrap gap-x-3">
          {accounts.map(({ name, agents }) => (
            <span key={agents[0]} className="flex max-w-full min-w-0 items-center gap-1">
              <span className="flex shrink-0 gap-0.5">
                {agents.map((a) => (
                  <AgentIcon key={a} command={a} size={13} />
                ))}
              </span>
              <span className="truncate">{name}</span>
            </span>
          ))}
        </span>
      )}
    </>
  );
}

/** The filter's value for projects whose agents use no account. */
const NO_ACCOUNT = "";

/** The projects the sidebar's account filter lets through, with the filter's menu items. */
export function useAccountFilter(projects: Project[]) {
  const { data: agents } = useAgentSettings();
  const { data: isolation } = useIsolationSettings();
  const filter = useUi((s) => s.accountFilter);
  const setFilter = useUi((s) => s.setAccountFilter);
  const accounts = agents?.accounts ?? [];
  if (!agents || !isolation || accounts.length === 0) {
    return { visible: projects, label: null, items: [], hasAccounts: false };
  }
  const accountsOfProject = new Map(
    projects.map((p) => [p, projectAccounts(p, agents, isolation).map((a) => a.account.id)] as const),
  );
  const matches = (p: Project, value: string) => {
    const ids = accountsOfProject.get(p)!;
    return value === NO_ACCOUNT ? ids.length === 0 : ids.includes(value);
  };
  const known = filter === NO_ACCOUNT || accounts.some((a) => a.id === filter);
  const selected = known ? filter : null;
  const visible = selected === null ? projects : projects.filter((p) => matches(p, selected));
  const choice = (value: string | null, label: string, icon?: React.ReactNode) => ({
    key: value ?? "all",
    label,
    icon,
    checked: selected === value,
    onSelect: () => setFilter(value),
  });
  const items = [
    choice(null, "All projects"),
    ...builtInAgents()
      .flatMap(({ executable }) => accountsOf(agents, executable))
      .map((a) => choice(a.id, accountName(accounts, a), <AgentIcon command={a.agent} size={15} />)),
    ...(projects.some((p) => matches(p, NO_ACCOUNT)) ? [choice(NO_ACCOUNT, "Without account")] : []),
  ];
  const account = accounts.find((a) => a.id === selected);
  const label = account
    ? `${agentTitle(account.agent)}: ${accountName(accounts, account)}`
    : selected === NO_ACCOUNT
      ? "Without account"
      : null;
  return { visible, label, items, hasAccounts: true };
}

export function AccountFilterMenu({ filter, size }: { filter: ReturnType<typeof useAccountFilter>; size: number }) {
  if (!filter.hasAccounts) return null;
  return (
    <Menu
      trigger={(toggle) => (
        <IconButton label={filter.label ? `Showing projects on ${filter.label}` : "Filter by account"} onClick={toggle}>
          <ListFilter size={size} className={clsx(filter.label && "text-accent")} />
        </IconButton>
      )}
      items={filter.items}
    />
  );
}

export function AddProjectMenu({ addProject, size }: { addProject: ReturnType<typeof useAddProject>; size: number }) {
  const openDialog = useUi((s) => s.openDialog);
  return (
    <Menu
      trigger={(toggle) => (
        <IconButton label="Add project" onClick={toggle}>
          <Plus size={size} />
        </IconButton>
      )}
      items={[
        { label: "New…", icon: <FolderPlus size={13} />, onSelect: () => openDialog({ kind: "newProject" }) },
        { label: "Add local repository or folder…", icon: <FolderGit2 size={13} />, onSelect: () => addProject.mutate() },
        {
          label: "Add remote repository or folder (SSH)…",
          icon: <Server size={13} />,
          onSelect: () => openDialog({ kind: "addRemoteProject" }),
        },
      ]}
    />
  );
}

/** Reorders the shown `projects` by dragging; projects the filter hides keep their places in `all`. */
export function useProjectReorder(projects: Project[], all: Project[]) {
  const reorder = useReorderProjects();
  const [dragging, setDragging] = useState<string | null>(null);
  const [drop, setDrop] = useState<number | null>(null);
  const endedDrag = useRef(false);
  const navRef = useRef<HTMLElement>(null);

  function startDrag(e: React.PointerEvent<HTMLElement>, id: string) {
    const nav = navRef.current;
    if (e.button !== 0 || !nav) return;
    const header = e.currentTarget;
    const { pointerId, clientY: startY } = e;
    const from = projects.findIndex((p) => p.id === id);
    let middles: number[] | null = null;
    let at: number | null = null;
    endedDrag.current = false;

    const move = (ev: PointerEvent) => {
      if (!middles) {
        if (Math.abs(ev.clientY - startY) < 4) return;
        header.setPointerCapture(pointerId);
        middles = [...nav.querySelectorAll<HTMLElement>("[data-project]")].map((n) => {
          const rect = n.getBoundingClientRect();
          return rect.top + rect.height / 2 + nav.scrollTop;
        });
        setDragging(id);
        document.body.style.cursor = "grabbing";
      }
      const y = ev.clientY + nav.scrollTop;
      const below = middles.findIndex((m) => y < m);
      const index = below === -1 ? middles.length : below;
      at = index === from || index === from + 1 ? null : index;
      setDrop(at);
    };

    const end = (ev: PointerEvent) => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", end);
      window.removeEventListener("pointercancel", end);
      if (!middles) return;
      endedDrag.current = true;
      document.body.style.cursor = "";
      setDragging(null);
      setDrop(null);
      if (ev.type !== "pointerup" || at === null) return;
      const reordered = projects.map((p) => p.id);
      reordered.splice(from, 1);
      reordered.splice(at > from ? at - 1 : at, 0, id);
      let i = 0;
      reorder.mutate(all.map((p) => (projects.includes(p) ? reordered[i++] : p.id)));
    };

    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", end);
    window.addEventListener("pointercancel", end);
  }

  const dragProps = (id: string) => ({
    onPointerDown: (e: React.PointerEvent<HTMLElement>) => startDrag(e, id),
    onClickCapture: (e: React.MouseEvent) => {
      if (endedDrag.current) e.stopPropagation();
      endedDrag.current = false;
    },
  });

  return { navRef, dragging, drop, dragProps };
}
