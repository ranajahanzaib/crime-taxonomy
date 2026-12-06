import AmbiguityWorkspace from "@/components/ambiguity-workspace";
import NibrsWorkspace from "@/components/nibrs-workspace";
import ResearchWorkspace from "@/components/research-workspace";
import iucr from "../../public/data/iucr.json";
import nibrs from "../../public/data/nibrs.json";

const fixedRoutes = [
  ["explore"],
  ["crosswalk"],
  ["crosswalk", "matrix"],
  ["ambiguities"],
  ["compare"],
  ["sources"],
  ["evidence"],
  ["changes"],
  ["methodology"],
];

export const dynamicParams = false;

export function generateStaticParams() {
  return [
    ...fixedRoutes.map((slug) => ({ slug })),
    ...iucr.map(({ iucr: code }) => ({ slug: ["classification", code] })),
    { slug: ["nibrs"] },
    ...nibrs.map(({ code }) => ({ slug: ["nibrs", code] })),
  ];
}

export default async function ResearchPage({
  params,
}: {
  params: Promise<{ slug: string[] }>;
}) {
  const { slug } = await params;
  if (slug[0] === "ambiguities") return <AmbiguityWorkspace />;
  if (slug[0] === "nibrs") return <NibrsWorkspace code={slug[1]} />;
  return <ResearchWorkspace path={slug} />;
}
