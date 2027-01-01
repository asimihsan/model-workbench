import type { Server } from "node:http";

export function serveSite(dist: string): Promise<{ server: Server; origin: string }>;
