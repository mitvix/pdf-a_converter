# Rust PDF/A Converter (ISO 19005)

Um aplicativo simples com interface gráfica para converter arquivos PDF em formatos compatíveis com ISO 19005 PDF/A.

## Interface nativa

<img width="545" height="357" alt="image" src="https://github.com/user-attachments/assets/36e8dbe4-27d9-4d09-9c44-fd8b5314224c" />


## Recursos

- Converte PDFs padrão em versões PDF/A conforme:
  
  - **PDF/A-1b** (ISO 19005-1) base antiga (1b foco visual; 1a acessibilidade).
  - **PDF/A-2b** (ISO 19005-2) mais usado hoje; aceita transparência, camadas, JPEG 2000 e padrões modernos de assinatura (níveis a, b, u).
  - **PDF/A-3b** (ISO 19005-3) permite anexar outros arquivos (como XML ou CSV).
  - **PDF/A-4** (ISO 19005-4) versão mais recente (base PDF 2.0, com foco em engenharia/arquivos incorporados).

## Requisitos

- Sistema operacional Windows ou Linux
- Ferramenta Rust instalada (recomendado usar nightly para melhor performance)

> Nota: Este aplicativo usa interface nativa Win32 no Windows e X11 no Linux, **sem dependências externas**. Foi projetado como uma solução zero-dependency.

## Uso

### No Windows:

1. Clique duas vezes no executável ou execute-o pelo terminal.
2. Clique em "1. Selecionar Arquivo .PDF" para escolher o seu arquivo PDF de entrada.
3. Selecione um dos padrões ISO 19005 (PDF/A-1b, PDF/A-2b, PDF/A-3b ou PDF/A-4).
4. Clique em "3. Converter para PDF/A (ISO 19005)" para gerar o arquivo de saída.

### No Linux:

1. Execute o aplicativo a partir do terminal:
   ```bash
   ./rust-pdf-a-converter
   ```
2. A interface mostrará os arquivos PDF disponíveis no diretório atual.
3. Clique em um nome de arquivo ou pressione "1. Carregar proximo arquivo .PDF" para selecionar um arquivo.
4. Escolha o padrão ISO 19005 desejado pelos campos de seleção.
5. Pressione "3. Converter para PDF/A (ISO 19005)" para iniciar a conversão.

## Compilação

Para compilar este aplicativo, você precisará ter o Rust https://rust-lang.org/ instalado:

```bash
rustc -o rust-pdf-a-converter src/main.rs
```

Para compilações no Windows:
```bash
cargo build --target x86_64-pc-windows-gnu
```

Para compilações no Linux (requer bibliotecas X11):
```bash
cargo build --target x86_64-unknown-linux-gnu
```

## Licença

Este código é Software Livre e está licenciado sob a Licença MIT - veja o arquivo [LICENSE](LICENSE) para detalhes.

## Suporte e Garantia

Nenhum, se encontrar erros, formas melhores de fazer algo ou bugs, fique a vontade para ajustar. Código revisado com Qwen3-Coder-30B-A3B-Instruct-Q2_K_L.


