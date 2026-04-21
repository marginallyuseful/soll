import { getUsers } from "../lib/db";

export function handleUsers(): Response {
  const users = getUsers();
  return Response.json({ users });
}
