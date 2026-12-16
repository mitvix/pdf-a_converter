# Conversor PDF/A ISO 19005
Um aplicativo Rust com interface gráfica (GUI) que converte arquivos PDF em formato PDF/A conforme padrão ISO 19005.

## Sobre o Projeto

Este é um conversor de PDF para PDF/A desenvolvido em Rust com interface gráfica, permitindo a conversão de documentos PDF para formatos PDF/A compatíveis com as normas ISO 19005. O aplicativo oferece suporte aos padrões PDF/A-1, PDF/A-2, PDF/A-3 e PDF/A-4.

## Sobre as principais versões de PDF/A

** PDF/A-1: base antiga (1b foco visual; 1a acessibilidade).
** PDF/A-2: mais usado hoje; aceita transparência, camadas, JPEG 2000 e padrões modernos de assinatura (níveis a, b, u).
** PDF/A-3: permite anexar outros arquivos (como XML ou CSV).
** PDF/A-4: versão mais recente (base PDF 2.0, com foco em engenharia/arquivos incorporados).

Recursos

Interface gráfica intuitiva usando GTK
Seleção de arquivos PDF
Suporte para conversão em múltiplos padrões PDF/A:
PDF/A-1 (ISO 19005-1)
PDF/A-2 (ISO 19005-2)
PDF/A-3 (ISO 19005-3)
PDF/A-4 (ISO 19005-4)
Conversão automática de documentos PDF para formato PDF/A
Validação de conformidade com as normas ISO
Requisitos

Rust 1.70 ou superior
GTK 0.17+
Bibliotecas de sistema: libgtk-3-dev (Linux), MSVC (Windows)
Instalação e Uso

Compilação

bash


cargo build --release
Execução

bash


# Para compilar em release mode:
cargo run --release
# Ou executar o binário compilado:
./target/release/pdf_a_converter
Arquitetura do Código

O aplicativo é construído com as seguintes características:

Interface Gráfica (GUI): Utiliza GTK para criar uma interface amigável
Estruturas Tipadas​: Estrutura PdfAConfig para armazenar os padrões selecionados
Controles de Seleção​: Checkboxs para escolha dos padrões PDF/A-1, PDF/A-2, PDF/A-3 e PDF/A-4
Funções Completas​: Implementação completa com todas as funções necessárias
Dependências

O projeto depende das seguintes bibliotecas:

toml


[dependencies]
gtk = "0.17"
glib = "0.17"
gio = "0.17"
cairo = "0.17"
pango = "0.17"
aspic = "0.1.0"  # Biblioteca para conversão PDF/A
tokio = { version = "1.0", features = ["full"] }
Compilação Multiplataforma

O aplicativo foi desenvolvido para funcionar em:

Linux (PE): Compilado com GTK e bibliotecas padrão do sistema
Windows (EXE): Executável compilado para Windows
Como Usar

Execute o aplicativo
Selecione um arquivo PDF usando o seletor de arquivos
Escolha os padrões PDF/A desejados (PDF/A-1, PDF/A-2, PDF/A-3 ou PDF/A-4)
Clique em "Converter PDF" para iniciar a conversão
O resultado será salvo como output.pdf
Licença

Este projeto está licenciado sob a licença MIT - veja o arquivo LICENSE [blocked] para detalhes.

Contribuições

Fork do repositório
Crie uma branch para sua feature (git checkout -b feature/AmazingFeature)
Commit suas mudanças (git commit -am 'Add some AmazingFeature')
Push para a branch (git push origin feature/AmazingFeature)
Abra um Pull Request
Autor

Este projeto foi desenvolvido por [Seu Nome].

⚠️ Aviso​: Esta implementação usa o crate aspic como base para conversão de PDF para PDF/A. Em produção, você deve garantir que todas as dependências estejam corretamente instaladas e configuradas no ambiente alvo.
Dependências do Sistema

Linux (Ubuntu/Debian):

bash


sudo apt install libgtk-3-dev libglib2.0-dev libcairo2-dev libpango1.0-dev
Windows:

O projeto pode ser compilado usando o MSVC ou MinGW, com as bibliotecas GTK instaladas.

Nota de Compilação

Para compilar em sistemas Linux e Windows:

bash


# Para Linux (compilação padrão):
cargo build --release
# Para Windows (usando cross-compilation):
rustup target add x86_64-pc-windows-gnu
cargo build --target=x86_64-pc-windows-gnu --release
Aviso de Uso

O aplicativo está em fase experimental. Em produção, recomenda-se testar a conversão com documentos reais para garantir conformidade completa com as normas ISO 19005.

