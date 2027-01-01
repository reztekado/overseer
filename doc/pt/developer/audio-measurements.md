<!-- en: 33ce7947919c52bb -->
# Medições de áudio

O crate `overseer-audio` mede amostras de áudio. A origem das amostras não importa: um stream, um arquivo, uma placa de som e o receptor de FM usam o mesmo código. O crate entrega somente valores. A comparação com um limite é tarefa do `overseer-rules`.

As funções recebem amostras em ponto flutuante de 64 bits. O fundo de escala é 1,0. A função `Block::channel_f64` do `overseer-sound` entrega amostras desse tipo.

## Medições

| Medição | Método |
|---|---|
| Loudness momentâneo e de curto prazo | EBU Tech 3341, versão 4: janelas de 400 ms e 3 s, com um novo valor a cada 10 ms |
| Loudness integrado | ITU-R BS.1770-6, com os dois gates |
| Faixa de loudness (loudness range) | EBU Tech 3342, versão 4 |
| True peak | ITU-R BS.1770-6, Anexo 2, com uma taxa de amostragem maior que a mínima |
| Pico das amostras, DC | Para cada canal |
| Nível RMS | AES17: um tom senoidal com pico no fundo de escala tem 0 dBFS |
| Clips | Três ou mais amostras seguidas no fundo de escala |
| Relação entre pico e loudness (PLR) | O maior true peak menos o loudness integrado |
| Relação entre pico e loudness de curto prazo (PSR) | AES Engineering Brief 373: o pico das amostras, que cai 0,5 dB por segundo, menos o loudness de curto prazo |
| Correlação, balanço, nível de side e mid | Para 400 ms e para a medição completa |
| Espectro | A potência média de cada linha para esquerdo, direito, mid e side, e a correlação de cada linha |
| Largura de banda | A maior frequência com mais que um dado nível em 1 Hz |

Não há norma para os clips e para a largura de banda. Por isso, esses valores são somente informação. A definição de clip não encontra um clip que um codec alterou depois. Nenhum teste com programas reais definiu um nível para a largura de banda.

## Uso

O `Meter` mede todos os valores, menos o espectro. Os resultados não mudam com o tamanho dos blocos.

1. Crie um `Meter` com a taxa de amostragem e a posição de cada canal. Um sinal mono pode usar `Channel::Front`, ou `Channel::DualMono` se o loudness dele deve ser igual ao de dois canais. A diferença é de 3 LU.
2. Chame `process` com as amostras. Ele chama a sua função com um `Step` a cada 10 ms.
3. Se a origem perder amostras, chame `restart` antes do próximo bloco. Assim, nenhuma janela contém amostras de antes e de depois da lacuna.
4. No fim, chame `restart` e depois `summary`. Assim, os picos incluem as últimas amostras.

O `Spectrum` mede o espectro médio. Use a janela `Hann` para programas, `BlackmanHarris` para encontrar um tom fraco perto de um tom forte, e `FlatTop` para medir o nível de um tom.

O `process` não reserva memória e não espera. Por isso, a callback de uma placa de som pode chamá-lo. Isso não vale para `new` e `summary`.

Para medir um arquivo WAV:

```
cargo run --release -p overseer-audio --example measure-wav -- arquivo.wav
```

## Exatidão

- **Filtro.** Em 48 kHz, o filtro de ponderação K tem os valores da Recomendação. De 32 kHz a 88,2 kHz, a resposta é a mesma, com diferença de até 0,02 dB. Em 16 kHz, a diferença é de 0,07 dB ou menos.
- **Taxas de amostragem altas.** A BS.1770-6 não permite áudio acima de 24 kHz no loudness. Acima de 48 kHz, o medidor usa o filtro passa-baixas da Tabela 6 da Recomendação e depois uma taxa menor. Os picos e os níveis usam todo o áudio.
- **True peak.** O cálculo usa 705,6 kHz ou mais para 44,1, 48, 88,2, 96, 176,4 e 192 kHz. Para um tom de até 20 kHz, o erro é menor que 0,05 dB. Em 44,1 kHz, um tom entre 20 kHz e 22,05 kHz pode ter um erro maior. As primeiras e as últimas 32 amostras de um sinal têm somente o pico das amostras, porque o sinal em volta delas não é conhecido.
- **Gates.** O programa pode operar por meses. Por isso, ele não guarda uma lista de todos os blocos. Ele soma os blocos em classes de 0,01 LU. Cada classe tem a soma exata dos seus blocos. Nos testes, o loudness integrado difere de uma lista completa em menos de 0,005 LU, e a faixa de loudness em menos de 0,02 LU.
- **Instruções do processador.** Todas as instruções dão o mesmo resultado, até o último bit.
- **Amostras inválidas.** O medidor troca por 0 um valor que não é um número ou que é maior que +120 dBFS. O campo `ChannelSummary::invalid` mostra a quantidade.

## Testes

Os testes calculam os sinais da EBU Tech 3341 (casos 1 a 6 e 9 a 23) e da EBU Tech 3342 (casos 1 a 4). Os casos de loudness também usam taxas de amostragem diferentes de 48 kHz. Todos os resultados estão na faixa permitida.

Estes testes não foram feitos:

- Os casos 7 e 8 da Tech 3341, e 5 e 6 da Tech 3342. São gravações que a EBU fornece. Elas não estão no repositório.
- Uma comparação com um instrumento calibrado.
- A velocidade em um Raspberry Pi.

Em um Intel Xeon de 2,1 GHz, o medidor precisa de aproximadamente 5 ms para 1 s de áudio estéreo em 48 kHz, e de 17 a 20 ms em 192 kHz.

## O LSP Referencer

As funções do plug-in [LSP Referencer](https://github.com/lsp-plugins/lsp-plugins-referencer) são uma referência para a lista de medições. O nosso código não contém código dele. O PSR dele segue o mesmo Engineering Brief.
