/** Leaf dependency: DB connection. Server-only by .server.ts convention. */
export function getConnectionPool() {
  return { host: "localhost", port: 5432, database: "remix_app" };
}
