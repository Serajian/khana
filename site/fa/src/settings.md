# تم‌ها و تنظیمات

![تنظیمات با تم‌ها، گزینه‌های خواندن و میان‌برها](../assets/images/settings.webp)

## هشت تم

<div class="themes">

![Khana](../assets/images/theme-khana.webp)
![Dusk](../assets/images/theme-dusk.webp)
![Dark](../assets/images/theme-dark.webp)
![Midnight](../assets/images/theme-midnight.webp)
![Nord](../assets/images/theme-nord.webp)
![Paper](../assets/images/theme-paper.webp)
![Sage](../assets/images/theme-sage.webp)
![Light](../assets/images/theme-light.webp)

</div>

Khana، Dusk، Dark، Midnight و Nord تیره‌اند. Paper، Sage و Light روشن‌اند. Dusk تغییرها را به جای سبز و قرمز با آبی و نارنجی نشان می‌دهد.

## خواندن

- **Default diff view**: نمایی که فایل تغییرکرده در آن باز می‌شود.
- **Text size**: اندازه‌ی متن کد، ترمینال و ویرایش فایل، از ۱۱ تا ۲۸ پیکسل. با <kbd>⌘=</kbd> و <kbd>⌘-</kbd> روی مک، یا <kbd>Ctrl+=</kbd> و <kbd>Ctrl+-</kbd> روی لینوکس، از هر جای برنامه عوض می‌شود. نام‌ها و دکمه‌های دور کد همان اندازه می‌مانند.
- **Wrap long lines**: شکستن خط‌های بلند.
- **Hide unchanged lines**: جمع کردن خط‌های بدون تغییر.

## ایجنت‌ها

- **Notify me when an agent finishes**: پیام تمام شدن کار.
- **Agent is done after no edits for**: ده ثانیه، یا بیشتر.

## به‌روزرسانی {#updates}

- **Look for a new version once a day**: وقتی نسخه‌ی تازه‌ای باشد، یک پیام خبر می‌دهد. تا **Update** را نزنید چیزی نصب نمی‌شود و نسخه‌ی تازه وقتی باز می‌شود که **Restart** را بزنید یا دفعه‌ی بعد خوانا را باز کنید.
- **Check now**: همین حالا بپرس.

خوانایی که خودتان ساخته باشید این‌جا فقط شماره‌ی نسخه‌اش را نشان می‌دهد. [از GitHub چه می‌پرسد](safety.md#updates) در صفحه‌ی امنیت آمده است.

## میان‌برها {#shortcuts}

JetBrains، VS Code یا Custom را انتخاب کنید. کنار هر دستور **Change** را بزنید و بعد کلیدهای تازه را. با اولین تغییر، مجموعه Custom می‌شود که کپی همان مجموعه‌ی قبلی شماست. اگر آن کلیدها مال دستور دیگری بوده باشند، خوانا می‌گوید کدام دستور حالا کلید ندارد. همه‌ی دستورها در [صفحه‌ی میان‌برها](shortcuts.md) هستند.

## جای تنظیمات {#where-settings-are-kept}

| سیستم | پوشه |
|---|---|
| مک | `~/Library/Application Support/Khana` |
| لینوکس | `~/.local/share/khana` |

برای پوشه‌ای دیگر، `KHANA_DATA` را تنظیم کنید.
