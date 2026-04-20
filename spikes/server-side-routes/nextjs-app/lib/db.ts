import { getConnectionPool } from "./connection";

/** Server-only DB utility. */
export async function query(sql: string) {
  const pool = getConnectionPool();
  console.log(`Querying ${pool.database}: ${sql}`);
  return [{ id: 1, name: "test" }];
}
