<!-- en: d24d927c3a2a9d55 -->
# Guia do usuário

O overseer vai medir e analisar transmissões de rádio FM e streams de áudio na internet. Ele vai comparar os sinais com normas e regras, e vai fornecer métricas técnicas e subjetivas de qualidade.

Ainda não há uma versão final para instalar, mas há [programas de teste](test-programs.md). O programa tem só a sua base, e mede só sinais de teste. [Usar o programa](program.md) descreve os comandos, os arquivos e as configurações. Este guia vai crescer junto com o programa.

## Sistemas previstos

- Windows 10 e Windows 11
- Fedora: as duas últimas versões com suporte, agora 44 e 45

O programa vai funcionar nestes processadores:

- x86_64: computadores PC comuns
- aarch64 (ARM de 64 bits): Raspberry Pi 3, 4 e 5, com Fedora

Para receber estações FM, o overseer usará um dongle RTL-SDR. No Windows, o dongle precisa do driver USB WinUSB, que você instala com a ferramenta Zadig.

O overseer vai funcionar no terminal do Linux e no console do Windows. A interface gráfica será uma página web, com o Google Chrome como navegador principal.
