/** Leaf dependency: DB connection pool. Server-only. */
export function getConnectionPool() {
  return { host: "localhost", port: 5432, database: "app" };
}
