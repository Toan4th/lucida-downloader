#!/usr/bin/env node

const { connect } = require("puppeteer-real-browser");

const URL = process.argv[2] || 'https://lucida.to/';
const headlessParam = process.argv[3] || 'headful';
const isHeadless = headlessParam === 'headless';

async function fetchCfClearance() {
    console.error(`[Puppeteer Real Browser] Fetching cf_clearance from ${URL} (mode: ${isHeadless ? 'headless' : 'headful'})...`);
    if (!isHeadless) {
        console.error('Note: This will open a browser window. Please solve any CAPTCHA if prompted.');
    }
    
    let browser, page;
    try {
        const response = await connect({
            headless: isHeadless,
            turnstile: true, // auto-solve turnstile if possible
            disableXvfb: false, // Don't use xvfb on Mac
            customConfig: {},
        });
        
        browser = response.browser;
        page = response.page;
        
        page.on('close', () => {
            console.error('\nPage closed by user. Aborting.');
            process.exit(2); // exit code 2 means USER aborted
        });
        
        await page.goto(URL, { waitUntil: 'domcontentloaded', timeout: 60000 });
        
        console.error('Page loaded. Checking cookies...');
        
        let attempts = 0;
        const maxAttempts = 120; // 2 minutes
        
        while (attempts < maxAttempts) {
            if (!browser.isConnected()) {
                console.error('\nBrowser disconnected. Aborting.');
                process.exit(2);
            }
            try {
                const pages = await browser.pages();
                if (pages.length === 0) {
                    console.error('\nAll pages closed. Aborting.');
                    process.exit(2);
                }
            } catch (e) {
                console.error('\nFailed to get pages. Aborting.');
                process.exit(2);
            }
            
            try {
                const content = await page.content();
                const isVerifying = content.includes("Verifying you are human") || content.includes("Just a moment...");
                
                if (!isVerifying) {
                    const cookies = await page.cookies();
                    const cfCookie = cookies.find(c => c.name === 'cf_clearance');
                    if (cfCookie) {
                        const ua = await page.evaluate(() => navigator.userAgent);
                        console.error('\nFound cf_clearance cookie!');
                        console.log(`USER_AGENT=${ua}`);
                        console.log(`COOKIE=${cfCookie.value}`);
                        
                        await browser.close();
                        process.exit(0);
                    }
                }
            } catch (err) {
                // Ignore temporary page errors
            }
            
            await new Promise(r => setTimeout(r, 1000));
            attempts++;
            
            if (attempts % 10 === 0) {
                console.error(`Still waiting... (${attempts}s)`);
            }
        }
        
        await browser.close();
        console.error('ERROR: Timeout waiting for cf_clearance cookie');
        process.exit(1);
        
    } catch (error) {
        if (browser) await browser.close();
        console.error('ERROR:', error.message);
        process.exit(1);
    }
}

fetchCfClearance();
