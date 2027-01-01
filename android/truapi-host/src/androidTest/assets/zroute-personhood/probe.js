(() => {
  const client = truapiTestSdk.getClientSync();

  function outcome(result) {
    if (result.isOk()) return { outcome: 'Ok' };
    const error = result.error;
    const reason = error.tag === 'Domain' && error.value.tag === 'V1' ? error.value.value : error;
    return { outcome: typeof reason === 'string' ? reason : reason.tag };
  }

  window.personhoodProbe = async (method, request) => {
    let response;
    try {
      if (method === 'legacy') {
        response = outcome(await client.account.createAccountProof(request));
      } else {
        const result = await client.account.createServicePersonhoodProof({
          ...request,
          expiresAt: BigInt(request.expiresAt),
        });
        response = outcome(result);
        if (result.isOk()) {
          const { proof, ringIndex, ringRevision } = result.value;
          response = { ...response, proof, ringIndex, ringRevision };
        }
      }
    } catch (error) {
      response = { outcome: 'SDK exception', detail: error.name };
    }
    probeReports.report(JSON.stringify(response));
  };

  probeReports.ready(client !== null);
})();
