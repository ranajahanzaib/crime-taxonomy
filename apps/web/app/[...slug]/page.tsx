import AmbiguityWorkspace from "@/components/ambiguity-workspace";
import NibrsWorkspace from "@/components/nibrs-workspace";
import ResearchWorkspace from "@/components/research-workspace";

export default async function ResearchPage({
  params,
  searchParams,
}: {
  params: Promise<{ slug: string[] }>;
  searchParams: Promise<Record<string, string | string[] | undefined>>;
}) {
  const [{ slug }, query] = await Promise.all([params, searchParams]);
  if (slug[0] === "ambiguities") return <AmbiguityWorkspace />;
  if (slug[0] === "nibrs") return <NibrsWorkspace code={slug[1]} />;
  const left = typeof query.left === "string" ? query.left : undefined;
  const right = typeof query.right === "string" ? query.right : undefined;
  return (
    <ResearchWorkspace path={slug} initialLeft={left} initialRight={right} />
  );
}
