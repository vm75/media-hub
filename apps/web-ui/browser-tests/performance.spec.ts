import { expect, test, type Page } from '@playwright/test';

async function signIn(page: Page, secret = 'a'.repeat(64)) {
  await page.goto('/');
  await page.getByLabel('Connection label').fill('Test grant');
  await page.getByLabel('Use legacy client token').check();
  await page.getByLabel('Client token', { exact: true }).fill(secret);
  await page.getByRole('button', { name: 'Connect', exact: true }).click();
}

test('production server compact catalog stays usable while an unrelated provider page is stalled', async ({page, request})=>{
  test.skip(process.env.MEDIA_HUB_PERF_FIXTURE !== '1', 'opt-in synthetic large portal');
  test.setTimeout(120_000);
  const portal='http://127.0.0.1:'+(process.env.MEDIA_HUB_PERF_PORT??'4185');
  const headers={Authorization:'Bearer '+'a'.repeat(64)};
  const sync=async(category?:string)=>{
    const response=await request.post('/api/v1/catalog/sync',{headers,data:{kind:'movie',...(category&&{category}),intent:'refresh'}});
    expect(response.status()).toBe(202);
    const value=await response.json();
    return value.id as string;
  };
  const waitJob=async(id:string)=>{
    await expect.poll(async()=>{
      const response=await request.get('/api/v1/catalog/sync/'+id,{headers});
      const value=await response.json();
      if(value.state==='failed')throw Error(value.error);
      return value.state;
    },{timeout:60_000}).toBe('completed');
  };
  await waitJob(await sync());
  await waitJob(await sync('4'));
  await signIn(page);
  await expect(page.getByText('Server connected')).toBeVisible();
  await page.getByRole('link',{name:'Movies',exact:true}).click();
  await page.getByRole('button',{name:'English Movies',exact:true}).click();
  const grid=page.locator('.catalog-virtual-grid');
  const first=grid.getByRole('button',{name:'English movie 0000',exact:true});
  const last=grid.getByRole('button',{name:'English movie 5999',exact:true});
  await expect(first).toBeVisible();
  await request.get(portal+'/__fixture/pause');
  const pending=await sync('6');
  try{
    await expect.poll(async()=>Boolean((await (await request.get(portal+'/__fixture/state')).json()).blocked)).toBe(true);
    const before=await (await request.get(portal+'/__fixture/state')).json();
    const rich:number[]=[];
    page.on('request',req=>{
      const url=new URL(req.url());
      if(url.pathname==='/api/v1/catalog'&&url.searchParams.get('kind')==='movie')
        rich.push(Number(url.searchParams.get('offset')));
    });
    await first.focus();
    await page.keyboard.press('End');
    await expect(last).toBeFocused();
    expect(await grid.locator('.card-link').count()).toBeLessThanOrEqual(120);
    await page.getByRole('button',{name:'Filter movies',exact:true}).click();
    await page.getByRole('searchbox',{name:'Filter movies'}).fill('5999');
    await expect(last).toBeVisible();
    await expect(grid.locator('.card-link')).toHaveCount(1);
    expect(rich.length).toBeLessThanOrEqual(2);
    const search=await request.get('/api/v1/search?q=English%20movie%205999&kind=movie',{headers});
    expect((await search.json()).items[0].title).toBe('English movie 5999');
    const after=await (await request.get(portal+'/__fixture/state')).json();
    expect(after.get_ordered_list).toBe(before.get_ordered_list);
  }finally{
    await request.get(portal+'/__fixture/release');
  }
  await waitJob(pending);
});
