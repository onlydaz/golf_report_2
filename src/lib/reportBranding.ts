import logoUrl from "../assets/logo-new-ocean.png";

export interface ReportBranding {
  logo: string;
  logoRatio: number;
  title: string;
  scope: string;
}

let logo: Promise<{ data: string; ratio: number }> | undefined;

async function loadLogo() {
  const response = await fetch(logoUrl);
  if (!response.ok) throw new Error("Không tải được logo New Ocean Group.");
  const blob = await response.blob();
  const data = await new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result));
    reader.onerror = () => reject(new Error("Không đọc được logo New Ocean Group."));
    reader.readAsDataURL(blob);
  });
  const image = new Image();
  await new Promise<void>((resolve, reject) => {
    image.onload = () => resolve();
    image.onerror = () => reject(new Error("Logo New Ocean Group không hợp lệ."));
    image.src = data;
  });
  return { data, ratio: image.naturalHeight / image.naturalWidth };
}

export async function reportBranding(scope: string): Promise<ReportBranding> {
  logo ??= loadLogo().catch(error => { logo = undefined; throw error; });
  const image = await logo;
  return {
    logo: image.data, logoRatio: image.ratio,
    title: "BÁO CÁO CHẤT LƯỢNG GẬY GOLF",
    scope,
  };
}
