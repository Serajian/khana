# Terminal and problems

## Terminal

Every project has its own terminal. It starts your shell in the project folder and keeps running when you go to another project. While you type in it, keys go to your shell. The keys of the panels still work, so there is always a way out. If you close a project while something still runs in its terminal, Khana asks first.

![The terminal of a project below its code](../assets/images/terminal.webp)

## Language servers

Khana finds out which language a project is written in and starts its language server. Only the project in front has one running. The server of the project you leave is stopped, so ten open projects do not cost ten servers.

| Language | Server |
|---|---|
| Go | `gopls` |
| TypeScript and JavaScript | `typescript-language-server` |
| Rust | `rust-analyzer` |
| Terraform | `terraform-ls` |

If a server is missing, Khana offers to install it. It does nothing without your click.

![An offer to install a language server](../assets/images/server-offer.webp)

With a server running you get the **Problems** panel, wavy lines under the code, and **Go to definition**.

![The Problems panel and the outline of a file](../assets/images/problems.webp)

## Structure

The Structure panel lists the functions and types of the open file. It works without a language server.

Khana colours Go, TypeScript, JavaScript, Rust, Kotlin, Python, SQL, Protocol Buffers, Terraform, shell scripts, HTML, CSS, JSON, YAML, TOML and Markdown.
