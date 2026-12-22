import { type QueryKey, useQueryClient } from "@tanstack/react-query";

import { errorMessage } from "./api";
import { toast } from "./toast";

/** Runs an action, then refreshes `queryKeys`; a failure shows as a toast. */
export function useAct(...queryKeys: QueryKey[]) {
  const qc = useQueryClient();
  return async (action: () => Promise<unknown>) => {
    try {
      await action();
      await Promise.all(queryKeys.map((queryKey) => qc.invalidateQueries({ queryKey })));
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  };
}
