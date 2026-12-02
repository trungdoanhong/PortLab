// Run a palette command registered by another module (e.g. ui-panels' "workspace.open").
import { usePalette } from "../components/palette/registry";

export function hasCommand(id: string): boolean {
  return !!usePalette.getState().commands[id];
}

/** Runs the command if registered, otherwise opens the palette so the user can search. */
export function runCommand(id: string) {
  const cmd = usePalette.getState().commands[id];
  if (cmd) void cmd.run();
  else usePalette.getState().setOpen(true);
}
